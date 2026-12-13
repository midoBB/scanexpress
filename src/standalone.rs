//! `scanexpress ocr FILE...`: the text layer for PDFs that already exist
//! (TRUTH.md §16, ticket 30).
//!
//! Each file is decided on by [`inspect`], read page by page (MuPDF renders it
//! at 200 dpi, §16.4), and gets the layer as an incremental update that
//! [`commit::replace`] swaps in only after the result has been read back and
//! checked. A file is never lost to OCR: on any error or panic it is as it was.

mod commit;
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

use self::{commit::Committed, render::Pages};

/// The resolution pages are rendered and read at (§15.4).
const DPI: u32 = 200;

/// Reads the lines of one page image of the given dpi.
type Reader<'a> = dyn FnMut(&Mat, u32) -> Result<Vec<Line>> + 'a;

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Skipped(String),
    Failed(String),
}

struct Finished {
    outcome: Outcome,
    /// The reader panicked, so what it holds may be broken.
    panicked: bool,
}

/// Does each of "files" in turn and writes one line per file, then a total, to
/// "out". Whether any file failed.
pub fn run(files: &[PathBuf], languages: Vec<Model>, redo: bool, out: &mut dyn Write) -> bool {
    let mut engine = Engine::new(languages.clone());
    let (mut done, mut skipped, mut failed) = (0, 0, 0);
    for file in files {
        let finished = process(file, SystemTime::now(), redo, &mut |page, dpi| {
            engine.read(page, dpi)
        });
        if finished.panicked {
            engine = Engine::new(languages.clone());
        }
        let line = match &finished.outcome {
            Outcome::Done => {
                done += 1;
                "done".to_owned()
            }
            Outcome::Skipped(reason) => {
                skipped += 1;
                format!("skipped: {reason}")
            }
            Outcome::Failed(error) => {
                failed += 1;
                format!("failed: {error}")
            }
        };
        let line = format!("{}: {}", file.display(), line.replace(['\n', '\r'], " "));
        tracing::info!("{line}");
        let _ = writeln!(out, "{line}");
    }
    let total = format!(
        "{} files: {done} done, {skipped} skipped, {failed} failed",
        files.len()
    );
    tracing::info!("{total}");
    let _ = writeln!(out, "{total}");
    let _ = out.flush();
    failed > 0
}

fn process(path: &Path, now: SystemTime, redo: bool, read: &mut Reader) -> Finished {
    match catch_unwind(AssertUnwindSafe(|| try_process(path, now, redo, read))) {
        Ok(Ok(outcome)) => Finished {
            outcome,
            panicked: false,
        },
        Ok(Err(e)) => Finished {
            outcome: Outcome::Failed(format!("{e:#}")),
            panicked: false,
        },
        Err(payload) => {
            let what = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            tracing::error!("panic while reading {}: {what}", path.display());
            Finished {
                outcome: Outcome::Failed("OCR crashed (see the log); the file is unchanged".into()),
                panicked: true,
            }
        }
    }
}

fn try_process(path: &Path, now: SystemTime, redo: bool, read: &mut Reader) -> Result<Outcome> {
    if let Verdict::Skip(reason) = inspect(path, now, redo) {
        return Ok(Outcome::Skipped(reason.to_string()));
    }
    // Writes go to the file a link points at, not over the link.
    let target = fs::canonicalize(path).context("cannot find the file")?;
    // Taken before the bytes are, so that a change after it is seen.
    let stamp = commit::Stamp::of(&target).context("cannot read the file's size and time")?;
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
