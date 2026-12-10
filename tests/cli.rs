//! The command line of the built binary (TRUTH.md §4, steps 1–2).

use std::process::{Command, Output};

use tempfile::TempDir;

/// Runs the binary with nothing on its PATH, and with its home, config, log and
/// cache in a folder of its own.
fn scanexpress(args: &[&str]) -> Output {
    let home = TempDir::new().expect("temp dir");
    Command::new(env!("CARGO_BIN_EXE_scanexpress"))
        .args(args)
        // An empty PATH entry means the current folder.
        .current_dir(home.path())
        .env("PATH", "")
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path().join("config"))
        .env("XDG_STATE_HOME", home.path().join("state"))
        .env("XDG_CACHE_HOME", home.path().join("cache"))
        .output()
        .expect("the binary runs")
}

#[test]
fn help_lists_select_version_and_help_only() {
    let output = scanexpress(&["--help"]);
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    let flags: Vec<&str> = help
        .split_whitespace()
        .filter(|word| word.starts_with('-'))
        .map(|word| word.trim_end_matches(','))
        .collect();
    assert_eq!(
        flags,
        ["-s", "--select", "-h", "--help", "-V", "--version"],
        "{help}"
    );
}

#[test]
fn a_missing_scanimage_is_named_and_the_exit_is_a_failure() {
    let output = scanexpress(&[]);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("scanimage was not found on PATH"), "{error}");
}
