//! The background work on the pages of one document: each page is turned
//! upright (TRUTH.md §7) and enhanced (§6), then all of them go into a PDF (§8)
//! that is put in the save folder (§9).
//!
//! One thread does it in the order the pages were handed over, so the PDF keeps
//! the scan order and cannot be built before the last page is ready.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::{panic, thread};

use anyhow::{Context, Result, ensure};
use jiff::ZonedDateTime;
use opencv::{core::Mat, imgcodecs, prelude::*};

use super::Event;
use crate::{enhance, output, pdf, rotate};

pub struct Document {
    /// Where the page files are.
    pub page_folder: PathBuf,
    pub save_folder: PathBuf,
    pub dpi: u32,
    /// When the scan started.
    pub scanned: ZonedDateTime,
}

pub enum Job {
    Page(PathBuf),
    Build,
}

/// Starts the thread for `document`; its progress goes to `report`. `placing` is
/// held while the PDF is being moved into the save folder: whoever ends the
/// process takes it first, so that no half-copied PDF is left there.
pub fn spawn(
    document: Document,
    placing: Arc<Mutex<()>>,
    report: impl Fn(Event) + Send + 'static,
) -> Sender<Job> {
    let (jobs, queue) = mpsc::channel();
    thread::spawn(move || {
        let work = panic::AssertUnwindSafe(|| work(&document, &queue, &placing, &report));
        let failure = match panic::catch_unwind(work) {
            Ok(Ok(())) => return,
            Ok(Err(e)) => format!("{e:#}"),
            Err(_) => format!(
                "processing the pages crashed (see the log)\n{}",
                output::kept(&document.page_folder)
            ),
        };
        tracing::error!("{failure}");
        report(Event::Failed(failure));
    });
    jobs
}

/// Takes jobs until the PDF is built, a page fails or no more can come.
fn work(
    document: &Document,
    queue: &Receiver<Job>,
    placing: &Mutex<()>,
    report: &impl Fn(Event),
) -> Result<()> {
    let kept = || output::kept(&document.page_folder);
    let mut pages = Vec::new();
    for job in queue {
        match job {
            Job::Page(file) => {
                let page = process(&file, document.dpi, pages.len(), report)
                    .with_context(|| format!("cannot process {}", file.display()))
                    .with_context(kept)?;
                pages.push(page);
            }
            Job::Build => {
                let draft = document.page_folder.join("scan.pdf");
                pdf::write(&draft, &pages, document.dpi, &document.scanned, None)
                    .with_context(kept)?;
                let _placing = placing.lock().unwrap_or_else(PoisonError::into_inner);
                let placed = output::place(
                    &draft,
                    &document.page_folder,
                    &document.save_folder,
                    &document.scanned,
                )
                .map_err(|e| format!("{e:#}"))
                .inspect_err(|reason| tracing::error!("{reason}"));
                // Said before the lock is let go: whoever waits on it must
                // find the outcome.
                report(Event::Built(placed));
                break;
            }
        }
    }
    Ok(())
}

fn process(file: &Path, dpi: u32, index: usize, report: &impl Fn(Event)) -> Result<Mat> {
    let name = file.to_str().context("the path is not UTF-8")?;
    let raw = imgcodecs::imread(name, imgcodecs::IMREAD_COLOR)?;
    ensure!(!raw.empty(), "not a readable image");

    tracing::info!(page = %file.display(), "processing");
    let (rotation, confidence) = rotate::detect(&raw)?;
    let upright = rotate::apply(&raw, rotation)?;
    report(Event::Rotated {
        page: index,
        turn: rotate::is_sure(confidence).then_some(rotation),
    });
    let enhanced = enhance::v2(&upright, dpi)?;
    report(Event::Enhanced { page: index });
    Ok(enhanced)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use opencv::core::{CV_8UC3, Scalar, Vector};
    use tempfile::TempDir;

    use super::*;

    struct Scan {
        _dir: TempDir,
        pages: PathBuf,
        save: PathBuf,
        jobs: Sender<Job>,
        events: Receiver<Event>,
    }

    fn scan() -> Scan {
        let dir = TempDir::new().unwrap();
        let pages = dir.path().join("scan_20260307_090502");
        let save = dir.path().join("inbox");
        fs::create_dir(&pages).unwrap();
        fs::create_dir(&save).unwrap();
        let document = Document {
            page_folder: pages.clone(),
            save_folder: save.clone(),
            dpi: 300,
            scanned: "2026-03-07T09:05:02+01:00[+01:00]".parse().unwrap(),
        };
        let (report, events) = mpsc::channel();
        let jobs = spawn(document, Arc::default(), move |event| {
            report.send(event).unwrap();
        });
        Scan {
            _dir: dir,
            pages,
            save,
            jobs,
            events,
        }
    }

    impl Scan {
        /// Hands over a blank page of the given size.
        fn page(&self, name: &str, width: i32, height: i32) {
            let file = self.pages.join(name);
            let paper = Scalar::all(220.0);
            let page = Mat::new_rows_cols_with_default(height, width, CV_8UC3, paper).unwrap();
            imgcodecs::imwrite(file.to_str().unwrap(), &page, &Vector::new()).unwrap();
            self.jobs.send(Job::Page(file)).unwrap();
        }

        fn next(&self) -> Event {
            self.events.recv_timeout(Duration::from_secs(60)).unwrap()
        }
    }

    #[test]
    fn the_pdf_holds_every_page_in_the_order_handed_over() {
        let scan = scan();
        // The first page is much the slowest.
        scan.page("page_001_A.png", 1500, 2100);
        scan.page("page_001_B.png", 300, 200);
        scan.page("page_002_A.png", 200, 300);
        scan.jobs.send(Job::Build).unwrap();

        // A blank page has no orientation to be sure of.
        for index in 0..3 {
            assert!(matches!(scan.next(), Event::Rotated { page, turn: None } if page == index));
            assert!(matches!(scan.next(), Event::Enhanced { page } if page == index));
        }
        let Event::Built(Ok(pdf)) = scan.next() else {
            panic!("no PDF");
        };
        assert_eq!(pdf, scan.save.join("scan_20260307_090502.pdf"));
        let text = String::from_utf8_lossy(&fs::read(&pdf).unwrap()).into_owned();
        let boxes: Vec<&str> = text
            .split("/MediaBox ")
            .skip(1)
            .map(|rest| &rest[..=rest.find(']').unwrap()])
            .collect();
        assert_eq!(boxes, ["[0 0 360 504]", "[0 0 72 48]", "[0 0 48 72]"]);
        assert!(!scan.pages.exists());
    }

    #[test]
    fn a_pdf_that_cannot_be_placed_is_the_result_of_the_build() {
        let scan = scan();
        scan.page("page_001.png", 200, 300);
        fs::remove_dir(&scan.save).unwrap();
        scan.jobs.send(Job::Build).unwrap();
        scan.next();
        scan.next();

        let Event::Built(Err(reason)) = scan.next() else {
            panic!("not a failed build");
        };

        assert!(reason.contains(scan.pages.to_str().unwrap()), "{reason}");
        assert!(scan.pages.join("page_001.png").is_file());
    }

    #[test]
    fn a_page_that_cannot_be_read_stops_the_document_and_keeps_the_pages() {
        let scan = scan();
        let broken = scan.pages.join("page_001.png");
        fs::write(&broken, "not an image").unwrap();
        scan.jobs.send(Job::Page(broken.clone())).unwrap();

        let Event::Failed(reason) = scan.next() else {
            panic!("not a failure");
        };

        assert!(reason.contains("page_001.png"), "{reason}");
        assert!(reason.contains(scan.pages.to_str().unwrap()), "{reason}");
        assert!(broken.is_file());
        assert_eq!(fs::read_dir(&scan.save).unwrap().count(), 0);
    }
}
