//! What "ocrdir" works through: the PDFs of a folder, and the lock that lets
//! one run at a time (TRUTH.md §16, ticket 32).

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

/// One thing to report.
pub enum Found {
    /// A file, or a link, to decide about.
    Pdf(PathBuf),
    /// A subfolder that cannot be listed.
    Unlisted(PathBuf, String),
}

impl Found {
    pub fn path(&self) -> &Path {
        match self {
            Self::Pdf(path) | Self::Unlisted(path, _) => path,
        }
    }
}

/// Every file named "*.pdf" (in any case) directly in "dir", or with
/// "recursive" below it too, sorted by path. Hidden subfolders (sync tools
/// keep old versions there) and linked subfolders are not entered.
///
/// Fails only if "dir" itself cannot be listed.
pub fn list(dir: &Path, recursive: bool) -> Result<Vec<Found>> {
    let mut found = Vec::new();
    let mut folders = scan_folder(dir, recursive, &mut found)
        .with_context(|| format!("cannot read the folder {}", dir.display()))?;
    while let Some(folder) = folders.pop() {
        match scan_folder(&folder, recursive, &mut found) {
            Ok(more) => folders.extend(more),
            Err(e) => found.push(Found::Unlisted(
                folder,
                format!("cannot read the folder: {e}"),
            )),
        }
    }
    found.sort_by(|a, b| a.path().cmp(b.path()));
    Ok(found)
}

/// Adds the PDFs of one folder to "found"; the subfolders still to list.
fn scan_folder(
    folder: &Path,
    recursive: bool,
    found: &mut Vec<Found>,
) -> std::io::Result<Vec<PathBuf>> {
    let mut folders = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        // Of the entry itself: a link is not followed.
        if entry.file_type()?.is_dir() {
            let hidden = entry.file_name().as_encoded_bytes().starts_with(b".");
            if recursive && !hidden {
                folders.push(path);
            }
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            // A link to a folder is not a file, whatever its name.
            && !path.is_dir()
        {
            found.push(Found::Pdf(path));
        }
    }
    Ok(folders)
}

/// Takes the lock at "path" for as long as the file returned lives; "None" if
/// another process has it.
pub fn lock(path: &Path) -> Result<Option<File>> {
    let context = || format!("cannot lock {}", path.display());
    crate::config::create_parent_folder(path).with_context(context)?;
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .with_context(context)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e).with_context(context),
    }
}
