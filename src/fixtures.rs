//! The private test fixtures of TRUTH.md §10.

use std::{
    env, fs,
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
};

use opencv::{core::Mat, imgcodecs, prelude::*};

pub fn dir() -> PathBuf {
    env::var_os("SCANEXPRESS_FIXTURES").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/private"),
        PathBuf::from,
    )
}

/// Held by a test that keeps every core busy for long, and by one that times
/// its work, so that the first does not fail the second.
pub fn cores() -> MutexGuard<'static, ()> {
    static CORES: Mutex<()> = Mutex::new(());
    CORES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The fixture folders that hold every one of `files`, sorted. Empty when there
/// are no fixtures, as in CI.
pub fn holding(files: &[&str]) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir()) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .map(|entry| entry.expect("readable fixtures folder").path())
        .filter(|dir| files.iter().all(|file| dir.join(file).is_file()))
        .collect();
    dirs.sort();
    dirs
}

pub fn read(path: PathBuf) -> Mat {
    let path = path.to_str().expect("UTF-8 fixture path");
    let page = imgcodecs::imread(path, imgcodecs::IMREAD_COLOR).unwrap();
    assert!(!page.empty(), "cannot read {path}");
    page
}
