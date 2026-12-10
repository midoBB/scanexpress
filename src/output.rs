//! Output naming and placement (TRUTH.md §9).

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use jiff::ZonedDateTime;

/// `scan_<YYYYMMDD_HHMMSS>` from the time the scan started: what its page
/// folder and PDF are called.
pub fn scan_name(scanned: &ZonedDateTime) -> String {
    format!("scan_{}", scanned.strftime("%Y%m%d_%H%M%S"))
}

/// What a failed scan says about its pages.
pub fn kept(page_folder: &Path) -> String {
    format!("the pages are kept in {}", page_folder.display())
}

/// Moves `pdf`, built in `page_folder`, into `save_folder`, named after the time
/// the scan started, and then deletes `page_folder`. Returns where the PDF is
/// now. No existing file is overwritten.
///
/// On failure the page folder is kept, and the error says where it is.
pub fn place(
    pdf: &Path,
    page_folder: &Path,
    save_folder: &Path,
    scanned: &ZonedDateTime,
) -> Result<PathBuf> {
    place_with(
        |from, to| fs::rename(from, to),
        pdf,
        page_folder,
        save_folder,
        scanned,
    )
}

fn place_with(
    rename: impl FnOnce(&Path, &Path) -> io::Result<()>,
    pdf: &Path,
    page_folder: &Path,
    save_folder: &Path,
    scanned: &ZonedDateTime,
) -> Result<PathBuf> {
    let target = move_into(rename, pdf, save_folder, &scan_name(scanned))
        .with_context(|| kept(page_folder))?;
    tracing::info!(path = %target.display(), "placed");
    // Have the new name on disk before the pages go. Not every filesystem can
    // sync a folder, and the PDF is in place either way.
    if let Err(e) = File::open(save_folder).and_then(|folder| folder.sync_all()) {
        tracing::warn!("cannot sync {}: {e}", save_folder.display());
    }
    // The PDF is safe by now, so a folder left behind is not a failed scan.
    if let Err(e) = fs::remove_dir_all(page_folder) {
        tracing::warn!("cannot delete {}: {e}", page_folder.display());
    }
    Ok(target)
}

/// Moves the file at `pdf` into `folder` under a free name made from `stem`.
/// Across filesystems it is copied, and the original is left for the caller to
/// delete.
fn move_into(
    rename: impl FnOnce(&Path, &Path) -> io::Result<()>,
    pdf: &Path,
    folder: &Path,
    stem: &str,
) -> Result<PathBuf> {
    // A rename moves no data, so the content has to be on disk already.
    File::open(pdf)
        .and_then(|file| file.sync_all())
        .with_context(|| format!("cannot sync {}", pdf.display()))?;
    let (target, mut file) = reserve(folder, stem)?;
    // Only the empty file reserved above is replaced.
    let moved = match rename(pdf, &target) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => copy(pdf, &mut file),
        other => other,
    };
    if let Err(e) = moved {
        // Leave nothing that could be taken for the scan.
        if let Err(e) = fs::remove_file(&target) {
            tracing::warn!("cannot delete {}: {e}", target.display());
        }
        return Err(e).context(format!(
            "cannot move {} to {}",
            pdf.display(),
            target.display()
        ));
    }
    Ok(target)
}

/// Copies the content of the file at `from` into `to` and waits for the disk to
/// have it.
fn copy(from: &Path, to: &mut File) -> io::Result<()> {
    io::copy(&mut File::open(from)?, to)?;
    to.sync_all()
}

/// Creates an empty file under the first free name among `<stem>.pdf`,
/// `<stem>_2.pdf`, … in `folder`. Creating it is what claims the name, so that
/// no existing file can be overwritten.
fn reserve(folder: &Path, stem: &str) -> Result<(PathBuf, File)> {
    let mut path = folder.join(format!("{stem}.pdf"));
    let mut number = 1;
    loop {
        match File::create_new(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                number += 1;
                path = folder.join(format!("{stem}_{number}.pdf"));
            }
            Err(e) => return Err(e).context(format!("cannot create {}", path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    /// A page folder holding a built PDF, and an empty save folder.
    struct Scan {
        _root: TempDir,
        pages: PathBuf,
        pdf: PathBuf,
        save: PathBuf,
    }

    fn scan() -> Scan {
        let root = TempDir::new().unwrap();
        let pages = root.path().join("scan_20260307_090502");
        let save = root.path().join("save");
        fs::create_dir(&pages).unwrap();
        fs::create_dir(&save).unwrap();
        let pdf = pages.join("document.pdf");
        fs::write(&pdf, "new scan").unwrap();
        fs::write(pages.join("page_001.png"), "page").unwrap();
        Scan {
            _root: root,
            pages,
            pdf,
            save,
        }
    }

    fn started() -> ZonedDateTime {
        "2026-03-07T09:05:02+01:00[+01:00]".parse().unwrap()
    }

    #[test]
    fn the_pdf_moves_to_the_save_folder_named_after_the_scan_start() {
        let scan = scan();

        let placed = place(&scan.pdf, &scan.pages, &scan.save, &started()).unwrap();

        assert_eq!(placed, scan.save.join("scan_20260307_090502.pdf"));
        assert_eq!(fs::read_to_string(placed).unwrap(), "new scan");
        assert!(!scan.pages.exists());
    }

    #[test]
    fn an_existing_file_is_kept_and_the_next_free_number_is_used() {
        let scan = scan();
        let first = scan.save.join("scan_20260307_090502.pdf");
        let second = scan.save.join("scan_20260307_090502_2.pdf");
        fs::write(&first, "older").unwrap();
        fs::write(&second, "old").unwrap();

        let placed = place(&scan.pdf, &scan.pages, &scan.save, &started()).unwrap();

        assert_eq!(placed, scan.save.join("scan_20260307_090502_3.pdf"));
        assert_eq!(fs::read_to_string(placed).unwrap(), "new scan");
        assert_eq!(fs::read_to_string(first).unwrap(), "older");
        assert_eq!(fs::read_to_string(second).unwrap(), "old");
    }

    /// What `rename` does between two filesystems.
    fn across_filesystems(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::CrossesDevices.into())
    }

    #[test]
    fn across_filesystems_the_pdf_is_copied_and_the_page_folder_deleted() {
        let scan = scan();
        let older = scan.save.join("scan_20260307_090502.pdf");
        fs::write(&older, "older").unwrap();

        let placed = place_with(
            across_filesystems,
            &scan.pdf,
            &scan.pages,
            &scan.save,
            &started(),
        )
        .unwrap();

        assert_eq!(placed, scan.save.join("scan_20260307_090502_2.pdf"));
        assert_eq!(fs::read_to_string(placed).unwrap(), "new scan");
        assert_eq!(fs::read_to_string(older).unwrap(), "older");
        assert!(!scan.pages.exists());
    }

    #[test]
    fn on_failure_the_page_folder_is_kept_and_its_path_reported() {
        let scan = scan();
        let missing = scan.save.join("unplugged");

        let error = place(&scan.pdf, &scan.pages, &missing, &started()).unwrap_err();

        let message = format!("{error:#}");
        assert!(message.contains(scan.pages.to_str().unwrap()), "{message}");
        assert_eq!(fs::read_to_string(scan.pdf).unwrap(), "new scan");
        assert!(scan.pages.join("page_001.png").exists());
    }

    #[test]
    fn a_failed_move_leaves_nothing_in_the_save_folder() {
        let scan = scan();
        let refused = |_: &Path, _: &Path| Err(io::ErrorKind::PermissionDenied.into());

        let result = place_with(refused, &scan.pdf, &scan.pages, &scan.save, &started());

        assert!(result.is_err());
        assert_eq!(fs::read_dir(&scan.save).unwrap().count(), 0);
        assert!(scan.pdf.exists());
    }
}
