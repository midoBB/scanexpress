//! Replacing a file the way "inbox-ocr" did (TRUTH.md §16.2): write beside
//! it, check, then rename over it. The original is never opened for writing,
//! so whatever goes wrong, a reader of its name sees the old file or the whole
//! new one.

use std::{
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Context, Result};

/// What a file looked like when it was read: if any of it differs by the time
/// the new file is ready, someone else has been at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    len: u64,
    modified: SystemTime,
    device: u64,
    inode: u64,
}

impl Stamp {
    pub fn of(path: &Path) -> io::Result<Self> {
        let meta = fs::metadata(path)?;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified()?,
            device: meta.dev(),
            inode: meta.ino(),
        })
    }

    pub fn len(&self) -> u64 {
        self.len
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Committed {
    Replaced,
    /// The file changed (or went) after it was read: left as it is.
    Changed,
}

/// The hidden temporary file, removed on drop unless it was renamed.
struct Temp {
    path: PathBuf,
    kept: bool,
}

impl Drop for Temp {
    fn drop(&mut self) {
        if !self.kept {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Puts the file "write" produces at "path", if "path" still looks like
/// "stamp". "verify" gets the new file's bytes as read back from the disk
/// after the sync. The mode of the old file is kept.
///
/// On any error, or a panic in "write" or "verify", the temporary file is
/// removed and "path" is untouched. A process killed meanwhile leaves its
/// hidden temporary file ("inspect" skips dotfiles) and "path" untouched.
pub fn replace(
    path: &Path,
    stamp: &Stamp,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    verify: impl FnOnce(&[u8]) -> Result<()>,
) -> Result<Committed> {
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = Temp {
        path: folder.join(format!(".scanexpress-ocr-{}.tmp", std::process::id())),
        kept: false,
    };
    let create = || {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp.path)
    };
    let mut file = match create() {
        // The name holds this process's id: what is there was left by a
        // killed process that had the id before, so it is nobody's.
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            fs::remove_file(&temp.path).and_then(|()| create())
        }
        other => other,
    }
    .with_context(|| format!("cannot create {}", temp.path.display()))?;
    write(&mut file).context("cannot write the new file")?;
    file.sync_all().context("cannot sync the new file")?;
    drop(file);

    let written = fs::read(&temp.path).context("cannot read the new file back")?;
    verify(&written)?;

    // The last look at the original: as late as possible before the rename.
    let permissions: Permissions = match (Stamp::of(path), fs::metadata(path)) {
        (Ok(now), Ok(meta)) if now == *stamp => meta.permissions(),
        _ => return Ok(Committed::Changed),
    };
    fs::set_permissions(&temp.path, permissions).context("cannot keep the file's mode")?;
    fs::rename(&temp.path, path).context("cannot replace the file")?;
    temp.kept = true;
    // The file is replaced whatever this says; only its durability is in doubt.
    if let Err(e) = File::open(folder).and_then(|folder| folder.sync_all()) {
        tracing::warn!(
            "replaced {}, but its folder was not synced: {e}",
            path.display()
        );
    }
    Ok(Committed::Replaced)
}

/// Writes "bytes".
pub fn bytes(bytes: &[u8]) -> impl FnOnce(&mut File) -> io::Result<()> + '_ {
    move |file| file.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use std::{os::unix::fs::PermissionsExt, process::Command, time::Duration};

    use super::*;

    fn original(dir: &Path) -> PathBuf {
        let path = dir.join("scan.pdf");
        fs::write(&path, b"the original").unwrap();
        path
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn replaces_the_file_and_keeps_its_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = original(dir.path());
        fs::set_permissions(&path, Permissions::from_mode(0o640)).unwrap();
        let stamp = Stamp::of(&path).unwrap();
        let done = replace(&path, &stamp, bytes(b"new"), |read| {
            assert_eq!(read, b"new");
            Ok(())
        });
        assert_eq!(done.unwrap(), Committed::Replaced);
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o640);
        assert_eq!(names(dir.path()), ["scan.pdf"]);
    }

    #[test]
    fn a_temporary_file_left_by_a_killed_process_does_not_stop_the_next_run() {
        let dir = tempfile::tempdir().unwrap();
        let path = original(dir.path());
        let stale = dir
            .path()
            .join(format!(".scanexpress-ocr-{}.tmp", std::process::id()));
        fs::write(&stale, b"half").unwrap();
        let stamp = Stamp::of(&path).unwrap();
        let done = replace(&path, &stamp, bytes(b"new"), |_| Ok(()));
        assert_eq!(done.unwrap(), Committed::Replaced);
        assert_eq!(names(dir.path()), ["scan.pdf"]);
    }

    #[test]
    fn a_failed_check_leaves_the_original_and_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = original(dir.path());
        let stamp = Stamp::of(&path).unwrap();
        let done = replace(&path, &stamp, bytes(b"new"), |_| anyhow::bail!("no good"));
        assert!(done.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"the original");
        assert_eq!(names(dir.path()), ["scan.pdf"]);
    }

    #[test]
    fn a_failed_write_leaves_the_original_and_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = original(dir.path());
        let stamp = Stamp::of(&path).unwrap();
        let done = replace(
            &path,
            &stamp,
            |_| Err(io::Error::other("disk full")),
            |_| Ok(()),
        );
        assert!(done.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"the original");
        assert_eq!(names(dir.path()), ["scan.pdf"]);
    }

    #[test]
    fn a_panic_leaves_the_original_and_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = original(dir.path());
        let stamp = Stamp::of(&path).unwrap();
        let caught = std::panic::catch_unwind(|| {
            let _ = replace(&path, &stamp, bytes(b"new"), |_| panic!("verify blew up"));
        });
        assert!(caught.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"the original");
        assert_eq!(names(dir.path()), ["scan.pdf"]);
    }

    #[test]
    fn a_file_that_changed_meanwhile_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = original(dir.path());
        let stamp = Stamp::of(&path).unwrap();
        // Same size, later time: only the mtime tells.
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(stamp.modified + Duration::from_secs(5))
            .unwrap();
        let done = replace(&path, &stamp, bytes(b"new"), |_| Ok(()));
        assert_eq!(done.unwrap(), Committed::Changed);
        assert_eq!(fs::read(&path).unwrap(), b"the original");
        assert_eq!(names(dir.path()), ["scan.pdf"]);
    }

    #[test]
    fn a_file_that_grew_or_went_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = original(dir.path());
        let stamp = Stamp::of(&path).unwrap();
        fs::write(&path, b"someone else wrote more").unwrap();
        let done = replace(&path, &stamp, bytes(b"new"), |_| Ok(()));
        assert_eq!(done.unwrap(), Committed::Changed);
        assert_eq!(fs::read(&path).unwrap(), b"someone else wrote more");

        fs::remove_file(&path).unwrap();
        let done = replace(&path, &stamp, bytes(b"new"), |_| Ok(()));
        assert_eq!(done.unwrap(), Committed::Changed);
        assert_eq!(names(dir.path()), Vec::<String>::new());
    }

    #[test]
    fn a_file_swapped_for_another_of_the_same_size_and_time_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = original(dir.path());
        let stamp = Stamp::of(&path).unwrap();
        // A different inode with the same length and mtime.
        let other = dir.path().join("other");
        fs::write(&other, b"the origina!").unwrap();
        File::options()
            .write(true)
            .open(&other)
            .unwrap()
            .set_modified(stamp.modified)
            .unwrap();
        fs::rename(&other, &path).unwrap();
        let done = replace(&path, &stamp, bytes(b"new"), |_| Ok(()));
        assert_eq!(done.unwrap(), Committed::Changed);
        assert_eq!(fs::read(&path).unwrap(), b"the origina!");
    }

    /// The child of the SIGKILL test below: writes half a file, then waits to
    /// be killed. Does nothing unless the parent set the folder.
    #[test]
    fn child_of_the_kill_test() {
        let Some(dir) = std::env::var_os("SCANEXPRESS_KILL_TEST_DIR") else {
            return;
        };
        let path = PathBuf::from(dir).join("scan.pdf");
        let stamp = Stamp::of(&path).unwrap();
        let _ = replace(
            &path,
            &stamp,
            |file| {
                file.write_all(&[7; 4096])?;
                file.sync_all()?;
                std::thread::sleep(Duration::from_secs(120));
                Ok(())
            },
            |_| Ok(()),
        );
    }

    #[test]
    fn a_sigkill_mid_write_leaves_the_original_and_no_half_file_under_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = original(dir.path());
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "standalone::commit::tests::child_of_the_kill_test",
            ])
            .env("SCANEXPRESS_KILL_TEST_DIR", dir.path())
            .spawn()
            .unwrap();
        // Wait until the child has written into its temporary file.
        let started = std::time::Instant::now();
        let temp = loop {
            let temp = names(dir.path())
                .into_iter()
                .find(|n| n.starts_with(".scanexpress-ocr-"));
            if let Some(temp) = temp
                && fs::metadata(dir.path().join(&temp)).is_ok_and(|m| m.len() > 0)
            {
                break temp;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "the child never wrote"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        // Kill signals SIGKILL: nothing runs in the child after this.
        child.kill().unwrap();
        child.wait().unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"the original");
        // Only a hidden file besides it.
        let mut left = names(dir.path());
        left.retain(|n| *n != temp);
        assert_eq!(left, ["scan.pdf"]);
        assert!(temp.starts_with('.'));
    }
}
