//! `scanexpress ocr FILE...` and `ocrdir [DIR]`: the text layer for PDFs that
//! already exist (TRUTH.md §16, tickets 30 and 32).
//!
//! Each file is decided on by [`inspect`], read page by page (MuPDF renders it
//! at 200 dpi, §16.4), and gets the layer as an incremental update that
//! [`commit::replace`] swaps in only after the result has been read back and
//! checked. A file is never lost to OCR: on any error or panic it is as it was.

mod commit;
mod folder;
mod render;

use std::{
    fs,
    io::Write,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

use anyhow::{Context, Result, ensure};
use jiff::Timestamp;
use mupdf::{Document, TextPageFlags};
use opencv::core::Mat;

use crate::{
    ocr::{Engine, Line, Model},
    pdf::{
        self,
        inspect::{Reason, Verdict, inspect},
        update::{self, Geometry, Update},
    },
};

use self::{commit::Committed, folder::Found, render::Pages};

/// The resolution pages are rendered and read at (§15.4).
const DPI: u32 = 200;

/// Reads the lines of one page image of the given dpi.
type Reader<'a> = dyn FnMut(&Mat, u32) -> Result<Vec<Line>> + 'a;

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// A dry run's "would be done".
    Go,
    Done,
    Skipped(String),
    Failed(String),
}

/// Does each of "files" in turn and writes one line per file, then a total, to
/// "out". Whether any file failed.
pub fn run(files: &[PathBuf], languages: Vec<Model>, redo: bool, out: &mut dyn Write) -> bool {
    let mut read = engine_reader(languages);
    let mut tally = Tally::default();
    for file in files {
        let outcome = process(file, SystemTime::now(), redo, &mut read);
        tally.report(file, outcome, out);
    }
    tally.total(Total::Ocr, out);
    !tally.failed.is_empty()
}

/// What "ocrdir" was asked to do.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub recursive: bool,
    pub redo: bool,
    /// Only say what would be done.
    pub dry_run: bool,
}

/// "ocrdir": one pass over the PDFs of "dir", like [`run`]. Unless it is a
/// dry run, "lock" is held meanwhile, and a second run does nothing. Whether
/// anything failed.
pub fn run_folder(
    dir: &Path,
    options: Options,
    languages: Vec<Model>,
    lock: &Path,
    out: &mut dyn Write,
) -> Result<bool> {
    let _lock = if options.dry_run {
        None
    } else {
        let Some(held) = folder::lock(lock)? else {
            let busy = "another ocrdir run is in progress; nothing done";
            tracing::info!("{busy}");
            writeln!(out, "{busy}")?;
            return Ok(false);
        };
        Some(held)
    };
    pass(
        dir,
        options,
        SystemTime::now(),
        &mut engine_reader(languages),
        out,
    )
}

/// The pass itself. Files are judged against the clock at "start", moved on by
/// the time the pass has taken.
fn pass(
    dir: &Path,
    options: Options,
    start: SystemTime,
    read: &mut Reader,
    out: &mut dyn Write,
) -> Result<bool> {
    let started = Instant::now();
    let mut tally = Tally::default();
    for found in folder::list(dir, options.recursive)? {
        let now = start + started.elapsed();
        let outcome = match &found {
            // Asked just before the file is read, not when it was listed.
            Found::Pdf(path) if path.is_symlink() => Outcome::Skipped("a symbolic link".into()),
            Found::Pdf(path) if options.dry_run => guarded(path, || {
                Ok(match inspect(path, now, options.redo) {
                    Verdict::Go => Outcome::Go,
                    Verdict::Skip(reason) => Outcome::Skipped(reason.to_string()),
                })
            }),
            Found::Pdf(path) => process(path, now, options.redo, read),
            Found::Unlisted(_, error) => Outcome::Failed(error.clone()),
        };
        tally.report(found.path(), outcome, out);
    }
    let total = if options.dry_run {
        Total::DryRun
    } else {
        Total::Ocrdir
    };
    tally.total(total, out);
    Ok(!tally.failed.is_empty())
}

/// Reads pages with one [`Engine`], made when the first page needs it. One
/// that panicked is dropped, as what it holds may be broken.
fn engine_reader(languages: Vec<Model>) -> impl FnMut(&Mat, u32) -> Result<Vec<Line>> {
    let mut kept = None;
    move |page, dpi| {
        let mut engine = kept
            .take()
            .unwrap_or_else(|| Engine::new(languages.clone()));
        let lines = engine.read(page, dpi);
        kept = Some(engine);
        lines
    }
}

/// Which command the last line is for.
#[derive(Debug, Clone, Copy)]
enum Total {
    Ocr,
    /// Names the files that failed.
    Ocrdir,
    DryRun,
}

#[derive(Default)]
struct Tally {
    go: usize,
    done: usize,
    skipped: usize,
    failed: Vec<PathBuf>,
}

impl Tally {
    /// Counts "outcome" and writes its line.
    fn report(&mut self, file: &Path, outcome: Outcome, out: &mut dyn Write) {
        let line = match outcome {
            Outcome::Go => {
                self.go += 1;
                "go".to_owned()
            }
            Outcome::Done => {
                self.done += 1;
                "done".to_owned()
            }
            Outcome::Skipped(reason) => {
                self.skipped += 1;
                format!("skipped: {reason}")
            }
            Outcome::Failed(error) => {
                self.failed.push(file.to_owned());
                format!("failed: {error}")
            }
        };
        say(&format!("{}: {line}", file.display()), out);
    }

    fn total(&self, kind: Total, out: &mut dyn Write) {
        let (go, done, skipped, failed) = (self.go, self.done, self.skipped, self.failed.len());
        let files = go + done + skipped + failed;
        let mut total = match kind {
            Total::DryRun => format!("{files} files: {go} to do, {skipped} skipped"),
            Total::Ocr | Total::Ocrdir => {
                format!("{files} files: {done} done, {skipped} skipped, {failed} failed")
            }
        };
        if failed > 0 && !matches!(kind, Total::Ocr) {
            // A dry run can fail too: a subfolder it cannot list.
            if matches!(kind, Total::DryRun) {
                total += &format!(", {failed} failed");
            }
            let names: Vec<String> = self
                .failed
                .iter()
                .map(|file| file.display().to_string())
                .collect();
            total += &format!(": {}", names.join(", "));
        }
        say(&total, out);
        let _ = out.flush();
    }
}

/// One line to "out" and to the log, whatever its parts hold.
fn say(line: &str, out: &mut dyn Write) {
    let line = line.replace(['\n', '\r'], " ");
    tracing::info!("{line}");
    let _ = writeln!(out, "{line}");
}

fn process(path: &Path, now: SystemTime, redo: bool, read: &mut Reader) -> Outcome {
    guarded(path, || try_process(path, now, redo, read))
}

/// What "work" on the file at "path" came to; an error or a panic is that
/// file's failure and no one else's.
fn guarded(path: &Path, work: impl FnOnce() -> Result<Outcome>) -> Outcome {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(e)) => Outcome::Failed(format!("{e:#}")),
        Err(payload) => {
            let what = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            tracing::error!("panic while reading {}: {what}", path.display());
            Outcome::Failed("OCR crashed (see the log); the file is unchanged".into())
        }
    }
}

fn try_process(path: &Path, now: SystemTime, redo: bool, read: &mut Reader) -> Result<Outcome> {
    // Writes go to the file a link points at, not over the link. Its size and
    // time are taken before anything is looked at, so that a change from here
    // on is seen.
    let target = fs::canonicalize(path);
    let stamp = target.as_ref().ok().map(|target| commit::Stamp::of(target));
    if let Verdict::Skip(reason) = inspect(path, now, redo) {
        return Ok(Outcome::Skipped(reason.to_string()));
    }
    let target = target.context("cannot find the file")?;
    let stamp = stamp
        .context("cannot find the file")?
        .context("cannot read the file's size and time")?;
    let current = fs::read(&target).context("cannot read the file")?;
    if current.len() as u64 != stamp.len() {
        return Ok(Outcome::Skipped(CHANGED.into()));
    }
    // What the layer goes on: with --redo, the file without the old one.
    let original = if redo {
        match update::strip(&current) {
            Ok(original) => original,
            Err(why) => return Ok(Outcome::Skipped(Reason::from(why).to_string())),
        }
    } else {
        &current
    };

    let mut update = Update::open(original)?;
    let geometry = update.pages().to_vec();
    let pages = Pages::open(original)?;
    ensure!(
        pages.count()? == geometry.len(),
        "MuPDF and the page tree disagree on the page count"
    );
    let mut lines = Vec::with_capacity(geometry.len());
    for (index, page) in geometry.iter().enumerate() {
        let started = Instant::now();
        let image = pages.render(index, DPI, page)?;
        let found = read(&image, DPI).with_context(|| format!("page {} failed", index + 1))?;
        tracing::info!(
            file = %path.display(),
            page = index + 1,
            lines = found.len(),
            ms = started.elapsed().as_millis() as u64,
            "page read"
        );
        lines.push(found);
    }
    pdf::add_text_layer(&mut update, &lines, DPI)?;
    let output = update.finish(env!("CARGO_PKG_VERSION"), Timestamp::now())?;
    let text_on: Vec<bool> = lines.iter().map(|page| !page.is_empty()).collect();

    let committed = commit::replace(&target, &stamp, commit::bytes(&output), |written| {
        ensure!(
            written == output.as_slice(),
            "the new file on the disk is not what was written"
        );
        check(original, written, &geometry, &text_on)
    })?;
    Ok(match committed {
        Committed::Replaced => Outcome::Done,
        Committed::Changed => Outcome::Skipped(CHANGED.into()),
    })
}

const CHANGED: &str = "changed while reading";

/// What the new file must be before it replaces the old: the old bytes as its
/// prefix, the same pages, sizes and rotations, the marker, and text that a
/// reader can extract from each page where OCR found lines.
fn check(original: &[u8], new: &[u8], pages: &[Geometry], text_on: &[bool]) -> Result<()> {
    ensure!(
        new.starts_with(original),
        "the new file does not start with the original's bytes"
    );
    update::verify(new, original.len(), pages)?;
    let document = Document::from_bytes(new, "application/pdf").context("MuPDF cannot open it")?;
    ensure!(
        document.page_count()? as usize == pages.len(),
        "the new file has another page count"
    );
    for (index, _) in text_on.iter().enumerate().filter(|(_, on)| **on) {
        let text = document
            .load_page(index as i32)?
            .to_text_page(TextPageFlags::empty())?
            .to_text()?;
        ensure!(
            !text.trim().is_empty(),
            "no text can be extracted from page {}, where OCR found lines",
            index + 1
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
