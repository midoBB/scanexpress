//! The command line of the built binary (TRUTH.md §4, steps 1–2).

use std::process::{Command, Output};

use tempfile::TempDir;

/// Runs the binary with nothing on its PATH, and with its home, config, log and
/// cache in a folder of its own.
fn scanexpress(args: &[&str]) -> Output {
    scanexpress_in(&TempDir::new().expect("temp dir"), args)
}

/// The same with "home" kept by the caller.
fn scanexpress_in(home: &TempDir, args: &[&str]) -> Output {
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

/// A file the command will not skip for being too new.
fn old_file(dir: &std::path::Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();
    path
}

#[test]
fn ocr_needs_no_scanner_and_names_each_file() {
    let dir = TempDir::new().unwrap();
    let text = old_file(dir.path(), "notes.txt", b"not a pdf");
    let missing = dir.path().join("missing.pdf");
    let output = scanexpress(&["ocr", text.to_str().unwrap(), missing.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}{stderr}");
    assert!(!stderr.contains("scanimage"), "{stderr}");
    assert_eq!(
        stdout,
        format!(
            "{}: skipped: not a PDF\n{}: skipped: cannot be read\n2 files: 0 done, 2 skipped, 0 failed\n",
            text.display(),
            missing.display()
        )
    );
    assert_eq!(std::fs::read(&text).unwrap(), b"not a pdf");
}

#[test]
fn ocr_asks_for_files_and_known_languages() {
    let none = scanexpress(&["ocr"]);
    assert!(!none.status.success());
    assert!(String::from_utf8_lossy(&none.stderr).contains("FILES"));

    for lang in ["de", "fr,fr", ""] {
        let output = scanexpress(&["ocr", "--lang", lang, "x.pdf"]);
        assert!(!output.status.success(), "{lang}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("--lang"), "{error}");
    }
    let output = scanexpress(&["--select", "ocr", "x.pdf"]);
    assert!(!output.status.success());
}

#[test]
fn ocr_help_names_its_options() {
    let output = scanexpress(&["ocr", "--help"]);
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("--lang") && help.contains("--redo"), "{help}");
}

#[test]
fn ocrdir_reads_the_save_folder_unless_told_another() {
    let home = TempDir::new().unwrap();
    let none = scanexpress_in(&home, &["ocrdir"]);
    assert!(!none.status.success());
    let error = String::from_utf8_lossy(&none.stderr);
    assert!(error.contains("save folder"), "{error}");

    let inbox = home.path().join("inbox");
    std::fs::create_dir(&inbox).unwrap();
    let text = old_file(&inbox, "notes.pdf", b"not a pdf");
    let config = home.path().join("config/scanexpress");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.yaml"),
        format!("save:\n  folder: {}\n", inbox.display()),
    )
    .unwrap();
    let output = scanexpress_in(&home, &["ocrdir", "--dry-run"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!(
            "{}: skipped: not a PDF\n1 files: 0 to do, 1 skipped\n",
            text.display()
        )
    );
    assert!(!home.path().join("state/scanexpress/ocrdir.lock").exists());
}

#[test]
fn a_second_ocrdir_run_says_so_and_touches_nothing() {
    let home = TempDir::new().unwrap();
    let inbox = TempDir::new().unwrap();
    // A file the run would otherwise write into.
    let bytes: &[u8] = include_bytes!("../src/standalone/testdata/scan.pdf");
    let scan = old_file(inbox.path(), "scan.pdf", bytes);
    let folder = inbox.path().to_str().unwrap();
    let state = home.path().join("state/scanexpress");
    std::fs::create_dir_all(&state).unwrap();
    // As the first run holds it.
    let lock = std::fs::File::create(state.join("ocrdir.lock")).unwrap();
    lock.lock().unwrap();

    let second = scanexpress_in(&home, &["ocrdir", folder]);
    assert!(second.status.success());
    assert_eq!(
        String::from_utf8_lossy(&second.stdout),
        "another ocrdir run is in progress; nothing done\n"
    );

    assert_eq!(std::fs::read(&scan).unwrap(), bytes);

    // It was one to do: without the lock it is not passed over.
    drop(lock);
    let next = scanexpress_in(&home, &["ocrdir", "--dry-run", folder]);
    assert_eq!(
        String::from_utf8_lossy(&next.stdout),
        format!("{}: go\n1 files: 1 to do, 0 skipped\n", scan.display())
    );
}
