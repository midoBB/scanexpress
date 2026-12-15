//! Scanner discovery and page acquisition (TRUTH.md §5).

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Instant;
use std::{env, fs, io};

use anyhow::{Context, Result, anyhow, bail};

use crate::config::Config;

/// A scanner as `scanimage -L` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scanner {
    /// SANE device name, e.g. `brother5:bus1;dev4`.
    pub device: String,
    /// Model description; empty when `scanimage` gives none.
    pub title: String,
}

/// Whether one or both sides of a sheet are scanned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sides {
    Simplex,
    Duplex,
}

/// Runs a command to its end. Tests stand in for `scanimage` here.
type Run<'a> = dyn FnMut(&mut Command) -> io::Result<Output> + 'a;

/// 24-bit colour as the `brother5` driver names it.
const COLOUR_MODE: &str = "24bit Color[Fast]";

/// Colour as the `pixma` driver (Canon flatbeds) names it.
const PIXMA_COLOUR_MODE: &str = "Color";

/// Whether `device` is a Canon `pixma` flatbed: no feeder, no duplex, and
/// none of the Brother's deskew and page-size options.
pub fn is_flatbed(device: &str) -> bool {
    driver(device) == "pixma"
}

/// Scans one sheet into `folder` and returns its page files in side order:
/// `page_NNN.png`, or `page_NNN_A.png` and `page_NNN_B.png`.
///
/// If the configured device cannot be opened, the scanner is looked up again,
/// the sheet is retried once, and a new device name is saved to
/// `config_path`.
pub fn scan_sheet(
    config: &mut Config,
    config_path: &Path,
    folder: &Path,
    sheet: u32,
    sides: Sides,
) -> Result<Vec<PathBuf>> {
    scan_sheet_with(
        &mut Command::output,
        config,
        config_path,
        folder,
        sheet,
        sides,
    )
}

fn scan_sheet_with(
    run: &mut Run,
    config: &mut Config,
    config_path: &Path,
    folder: &Path,
    sheet: u32,
    sides: Sides,
) -> Result<Vec<PathBuf>> {
    let device = config
        .scanner_device()
        .context("no scanner is configured; run with --select to choose one")?
        .to_owned();
    let dpi = config.resolution();
    let error = match acquire(run, &device, dpi, folder, sheet, sides) {
        Err(e) if is_open_failure(&e) => e,
        other => return other,
    };
    tracing::warn!("{error:#}; looking for the scanner again");

    let title = config.scanner_title().unwrap_or_default().to_owned();
    let found = scanimage_list(run)
        .and_then(|listed| resolve(&listed, &device, &title))
        .map_err(|e| {
            let hint = "run with --select to choose a scanner";
            anyhow!("{error:#}\n{e:#}\n{hint}")
        })?;
    if found.device != device {
        config.set_scanner(&found.device, &found.title);
        // The scan can still go ahead with a name that could not be saved.
        if let Err(e) = config.save(config_path) {
            tracing::error!("{e:#}");
        }
    }
    acquire(run, &found.device, dpi, folder, sheet, sides).map_err(|e| {
        if is_open_failure(&e) {
            anyhow!("{e:#}\nrun with --select to choose a scanner")
        } else {
            e
        }
    })
}

/// Whether `scanimage` failed because it could not open the device.
fn is_open_failure(error: &anyhow::Error) -> bool {
    error.to_string().contains("open of device")
}

/// One attempt at scanning a sheet with `device`.
fn acquire(
    run: &mut Run,
    device: &str,
    dpi: u32,
    folder: &Path,
    sheet: u32,
    sides: Sides,
) -> Result<Vec<PathBuf>> {
    let name = format!("page_{sheet:03}");
    let flatbed = is_flatbed(device);
    // A flatbed has one side to scan; the back is not scanned.
    let sides = if flatbed && sides == Sides::Duplex {
        tracing::warn!("{device} is a flatbed; scanning the front only");
        Sides::Simplex
    } else {
        sides
    };
    // A batch is written to a folder of its own, emptied first, so that only
    // the files of this attempt can be taken for its pages.
    let (work, output) = match sides {
        Sides::Simplex => (folder.to_owned(), Some(folder.join(format!("{name}.png")))),
        Sides::Duplex => (folder.join(format!("sheet_{sheet:03}")), None),
    };
    if sides == Sides::Duplex {
        match fs::remove_dir_all(&work) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                return Err(e).context(format!("cannot empty {}", work.display()));
            }
            _ => {}
        }
    }
    fs::create_dir_all(&work).with_context(|| format!("cannot create {}", work.display()))?;

    let mut command = Command::new("scanimage");
    let mode = if flatbed {
        PIXMA_COLOUR_MODE
    } else {
        COLOUR_MODE
    };
    let mut args = scan_args(device, dpi, mode, output.as_deref());
    if flatbed {
        // Only the flatbed's own source is kept (it is the default), and the
        // Brother's options do not exist.
        args.retain(|a| {
            let a = a.to_string_lossy();
            !a.starts_with("--source=") && !a.starts_with("--Auto")
        });
    }
    command.args(args);
    if sides == Sides::Duplex {
        command.current_dir(&work);
    }
    let started = Instant::now();
    let result = run(&mut command)
        .with_context(|| format!("scanning sheet {sheet}: cannot run {command:?}"))?;
    tracing::info!(?command, elapsed = ?started.elapsed(), status = %result.status, "scan");

    let stderr = String::from_utf8_lossy(&result.stderr);
    let stderr = stderr.trim();
    if !result.status.success() {
        bail!(
            "scanning sheet {sheet} failed ({}): {stderr}",
            result.status
        );
    }
    let pages = match output {
        Some(page) => Some(page).filter(|p| p.is_file()).into_iter().collect(),
        None => rename_batch(&work, folder, &name)?,
    };
    if pages.is_empty() {
        bail!("scanning sheet {sheet} produced no page: {stderr}");
    }
    Ok(pages)
}

/// The files of a one-sheet batch and the side each one holds.
const BATCH: [(&str, char); 2] = [("out1.png", 'A'), ("out2.png", 'B')];

/// Moves the `out1.png` (front) and `out2.png` (back) of a batch in `work` to
/// `<name>_A.png` and `<name>_B.png` in `folder`, and returns the new paths.
/// A side the scanner left out is skipped. Any other file means the batch ran
/// on past the sheet, and nothing is moved.
fn rename_batch(work: &Path, folder: &Path, name: &str) -> Result<Vec<PathBuf>> {
    for entry in fs::read_dir(work).with_context(|| format!("cannot read {}", work.display()))? {
        let file = entry?.file_name();
        if !BATCH.iter().any(|(out, _)| file == *out) {
            bail!(
                "more than one sheet was scanned; feed one sheet at a time (files kept in {})",
                work.display()
            );
        }
    }
    let mut pages = Vec::new();
    for (out, side) in BATCH {
        let from = work.join(out);
        if !from.is_file() {
            continue;
        }
        let page = folder.join(format!("{name}_{side}.png"));
        fs::rename(&from, &page).with_context(|| format!("cannot rename {}", from.display()))?;
        pages.push(page);
    }
    if pages.len() == 1 {
        tracing::warn!(page = %pages[0].display(), "only one side was scanned");
    }
    // An empty folder left behind does no harm.
    let _ = fs::remove_dir(work);
    Ok(pages)
}

/// The `scanimage` arguments for one sheet. With an `output` file only the
/// front is scanned; without one, both sides are scanned as a batch into the
/// working folder.
fn scan_args(device: &str, dpi: u32, mode: &str, output: Option<&Path>) -> Vec<OsString> {
    let target = match output {
        Some(file) => {
            let mut arg = OsString::from("--output-file=");
            arg.push(file);
            arg
        }
        None => "-b".into(),
    };
    let source = match output {
        Some(_) => "Automatic Document Feeder(left aligned)",
        None => "Automatic Document Feeder(left aligned,Duplex)",
    };
    let mut args: Vec<OsString> = vec![
        format!("--device-name={device}").into(),
        "--format=png".into(),
        target,
    ];
    // Without a limit the batch would go on to the next sheet fed in.
    if output.is_none() {
        args.push("--batch-count=2".into());
    }
    args.extend([
        format!("--resolution={dpi}").into(),
        format!("--mode={mode}").into(),
        format!("--source={source}").into(),
        "--AutoDeskew=yes".into(),
        "--AutoDocumentSize=yes".into(),
    ]);
    args
}

/// Fails with a clear message when `scanimage` cannot be run.
pub fn check_scanimage() -> Result<()> {
    check_on_path(env::var_os("PATH").as_deref())
}

/// The attached scanners; finding none is an error.
pub fn list_scanners() -> Result<Vec<Scanner>> {
    let listed = scanimage_list(&mut Command::output)?;
    if listed.is_empty() {
        bail!("no scanners found; check that the scanner is plugged in and turned on");
    }
    Ok(listed)
}

/// Finds the saved scanner among those attached now.
// [`scan_sheet`] does this itself, so nothing outside calls it.
#[expect(dead_code)]
pub fn resolve_device(saved_device: &str, saved_title: &str) -> Result<Scanner> {
    resolve(
        &scanimage_list(&mut Command::output)?,
        saved_device,
        saved_title,
    )
}

fn scanimage_list(run: &mut Run) -> Result<Vec<Scanner>> {
    let output = run(Command::new("scanimage").arg("-L")).context("cannot run scanimage -L")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("scanimage -L failed ({}): {}", output.status, stderr.trim());
    }
    Ok(parse_list(&String::from_utf8_lossy(&output.stdout)))
}

/// Reads the `device `NAME' is a TITLE` lines of `scanimage -L`.
fn parse_list(output: &str) -> Vec<Scanner> {
    output
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("device `")?;
            let (device, title) = rest
                .split_once("' is a ")
                .or_else(|| Some((rest.strip_suffix('\'')?, "")))?;
            Some(Scanner {
                device: device.to_owned(),
                title: title.trim().to_owned(),
            })
        })
        .collect()
}

/// Picks the listed scanner that is the saved one. Device names change when a
/// scanner is replugged, so the title is tried next, narrowed by the driver
/// when several scanners share it.
fn resolve(listed: &[Scanner], device: &str, title: &str) -> Result<Scanner> {
    if let Some(same) = listed.iter().find(|s| s.device == device) {
        return Ok(same.clone());
    }
    let mut matches: Vec<&Scanner> = listed
        .iter()
        .filter(|s| !title.is_empty() && s.title == title)
        .collect();
    if matches.len() > 1 {
        matches.retain(|s| driver(&s.device) == driver(device));
    }
    match matches[..] {
        [only] => Ok(only.clone()),
        [] => {
            bail!("scanner \"{title}\" ({device}) was not found; run with --select to choose one")
        }
        _ => bail!("several scanners match \"{title}\"; run with --select to choose one"),
    }
}

/// The part of a device name before the first `:`.
fn driver(device: &str) -> &str {
    device.split_once(':').map_or(device, |(driver, _)| driver)
}

/// Fails unless an executable `scanimage` is in one of the `path` folders.
fn check_on_path(path: Option<&OsStr>) -> Result<()> {
    let found = path.is_some_and(|path| {
        env::split_paths(path).any(|folder| {
            folder
                .join("scanimage")
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    });
    if !found {
        bail!("scanimage was not found on PATH; install SANE (package sane-utils)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::Permissions;
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;
    use tempfile::TempDir;

    fn scanner(device: &str, title: &str) -> Scanner {
        Scanner {
            device: device.to_owned(),
            title: title.to_owned(),
        }
    }

    /// Run by hand with the scanner attached and three sheets in the feeder;
    /// the third must be left there:
    /// `cargo test real_scanner -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a scanner"]
    fn real_scanner_scans_a_simplex_and_a_duplex_sheet() {
        let mut config = Config::load(&Config::default_path().unwrap()).unwrap();
        // Kept afterwards, so the pages can be looked at.
        let folder = TempDir::new().unwrap().keep();
        // A new device name goes to a copy, not to the user's config.
        let config_path = folder.join("config.yaml");
        println!("pages are in {}", folder.display());

        for (sheet, sides) in [(1, Sides::Simplex), (2, Sides::Duplex)] {
            let pages = scan_sheet(&mut config, &config_path, &folder, sheet, sides).unwrap();
            println!("{sides:?}: {pages:?}");
            let expected = match sides {
                Sides::Simplex => 1,
                Sides::Duplex => 2,
            };
            assert_eq!(pages.len(), expected);
            assert!(pages.iter().all(|page| page.is_file()));
        }
    }

    #[test]
    fn simplex_arguments_name_the_output_file() {
        let output = Path::new("/tmp/scan/page_001.png");
        assert_eq!(
            scan_args("brother5:bus2;dev2", 300, "24bit Color[Fast]", Some(output)),
            [
                "--device-name=brother5:bus2;dev2",
                "--format=png",
                "--output-file=/tmp/scan/page_001.png",
                "--resolution=300",
                "--mode=24bit Color[Fast]",
                "--source=Automatic Document Feeder(left aligned)",
                "--AutoDeskew=yes",
                "--AutoDocumentSize=yes",
            ]
        );
    }

    #[test]
    fn duplex_arguments_scan_a_batch_from_both_sides() {
        assert_eq!(
            scan_args("brother5:bus2;dev2", 600, "True Gray", None),
            [
                "--device-name=brother5:bus2;dev2",
                "--format=png",
                "-b",
                "--batch-count=2",
                "--resolution=600",
                "--mode=True Gray",
                "--source=Automatic Document Feeder(left aligned,Duplex)",
                "--AutoDeskew=yes",
                "--AutoDocumentSize=yes",
            ]
        );
    }

    #[test]
    fn parses_every_listed_device() {
        let output = "\
device `brother5:bus1;dev4' is a Brother DS-740D USB scanner
device `v4l:/dev/video0' is a Noname HP Wide Vision HD Camera: HP Wi virtual device
";
        assert_eq!(
            parse_list(output),
            [
                scanner("brother5:bus1;dev4", "Brother DS-740D USB scanner"),
                scanner(
                    "v4l:/dev/video0",
                    "Noname HP Wide Vision HD Camera: HP Wi virtual device"
                ),
            ]
        );
    }

    #[test]
    fn the_no_scanners_message_lists_nothing() {
        let output = "
No scanners were identified. If you were expecting something different,
check that the scanner is plugged in, turned on and detected by the
sane-find-scanner tool (if appropriate). Please read the documentation
which came with this software (README, FAQ, manpages).
";
        assert_eq!(parse_list(output), []);
    }

    #[test]
    fn a_device_without_a_title_is_listed_with_an_empty_one() {
        let output = "device `net:host:dev' is a   \ndevice `test:0'\n";
        assert_eq!(
            parse_list(output),
            [scanner("net:host:dev", ""), scanner("test:0", "")]
        );
    }

    const DS740D: &str = "Brother DS-740D USB scanner";

    fn resolved(listed: &[Scanner]) -> Result<Scanner> {
        resolve(listed, "brother5:bus1;dev4", DS740D)
    }

    #[test]
    fn the_saved_device_wins_when_still_listed() {
        let saved = scanner("brother5:bus1;dev4", DS740D);
        let twin = scanner("brother5:bus1;dev5", DS740D);
        assert_eq!(resolved(&[twin, saved.clone()]).unwrap(), saved);
    }

    #[test]
    fn a_scanner_moved_to_another_port_is_found_by_title() {
        let moved = scanner("brother5:bus2;dev2", DS740D);
        let other = scanner("v4l:/dev/video0", "Noname Camera virtual device");
        assert_eq!(resolved(&[other, moved.clone()]).unwrap(), moved);
    }

    #[test]
    fn the_driver_prefix_picks_among_several_title_matches() {
        let airscan = scanner("airscan:e0:Brother", DS740D);
        let moved = scanner("brother5:bus2;dev2", DS740D);
        assert_eq!(resolved(&[airscan, moved.clone()]).unwrap(), moved);
    }

    #[test]
    fn two_identical_models_are_an_error() {
        let listed = [
            scanner("brother5:bus2;dev2", DS740D),
            scanner("brother5:bus2;dev3", DS740D),
        ];
        let error = resolved(&listed).unwrap_err().to_string();
        assert!(error.contains("several"), "{error}");
        assert!(error.contains("--select"), "{error}");
    }

    #[test]
    fn no_match_is_an_error() {
        let other = scanner("v4l:/dev/video0", "Noname Camera virtual device");
        let several_on_other_drivers = [
            scanner("airscan:e0:Brother", DS740D),
            scanner("escl:http://host", DS740D),
        ];
        for listed in [&[][..], &[other], &several_on_other_drivers] {
            let error = resolved(listed).unwrap_err().to_string();
            assert!(error.contains("--select"), "{error}");
        }
    }

    #[test]
    fn a_blank_saved_title_matches_nothing() {
        let listed = [scanner("test:1", "")];
        assert!(resolve(&listed, "test:0", "").is_err());
    }

    /// What a finished `scanimage` leaves behind.
    fn exited(code: i32, stdout: &str, stderr: &str) -> io::Result<Output> {
        Ok(Output {
            status: ExitStatus::from_raw(code << 8),
            stdout: stdout.into(),
            stderr: stderr.into(),
        })
    }

    /// A config for the DS-740D, saved in a temp folder that also takes the
    /// scans.
    fn configured() -> (TempDir, Config, PathBuf) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yaml");
        let mut config = Config::load(&path).unwrap();
        config.set_scanner("brother5:bus1;dev4", DS740D);
        config.save(&path).unwrap();
        (dir, config, path)
    }

    fn output_file(command: &Command) -> Option<PathBuf> {
        command
            .get_args()
            .find_map(|a| a.to_str()?.strip_prefix("--output-file="))
            .map(PathBuf::from)
    }

    /// Writes the files a batch scan would, each holding its own name.
    fn write_batch(command: &Command, names: &[&str]) {
        let folder = command.get_current_dir().expect("batch without a folder");
        for name in names {
            fs::write(folder.join(name), name).unwrap();
        }
    }

    #[test]
    fn a_simplex_sheet_is_written_as_one_numbered_page() {
        let (dir, mut config, config_path) = configured();
        let folder = dir.path().join("scan_20261210_162652");
        let mut run = |command: &mut Command| {
            // The colour mode as docs/ds-740d-options.txt lists it, in full.
            assert!(command.get_args().any(|a| a == "--mode=24bit Color[Fast]"));
            fs::write(output_file(command).unwrap(), "front").unwrap();
            exited(0, "", "")
        };

        let pages = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            &folder,
            7,
            Sides::Simplex,
        )
        .unwrap();

        assert_eq!(pages, [folder.join("page_007.png")]);
        assert!(pages[0].is_file());
    }

    #[test]
    fn a_canon_flatbed_gets_only_the_options_it_has() {
        let (dir, mut config, config_path) = configured();
        config.set_scanner("pixma:04A91746_A8F475", "CANON Canon PIXMA MP280");
        let folder = dir.path().join("scan");
        let mut run = |command: &mut Command| {
            let args: Vec<String> = command
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            assert!(args.contains(&"--mode=Color".to_owned()));
            assert!(
                args.iter()
                    .all(|a| !a.starts_with("--source=") && !a.starts_with("--Auto"))
            );
            assert!(!args.contains(&"-b".to_owned()));
            fs::write(output_file(command).unwrap(), "front").unwrap();
            exited(0, "", "")
        };

        // A duplex request falls back to the front side.
        let pages = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            &folder,
            1,
            Sides::Duplex,
        )
        .unwrap();

        assert_eq!(pages, [folder.join("page_001.png")]);
    }

    #[test]
    fn a_duplex_sheet_returns_the_renamed_pages() {
        let (dir, mut config, config_path) = configured();
        let folder = dir.path().join("scan");
        let mut run = |command: &mut Command| {
            write_batch(command, &["out1.png", "out2.png"]);
            exited(0, "", "")
        };

        let pages = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            &folder,
            2,
            Sides::Duplex,
        )
        .unwrap();

        assert_eq!(
            pages,
            [folder.join("page_002_A.png"), folder.join("page_002_B.png")]
        );
        assert_eq!(fs::read_to_string(&pages[0]).unwrap(), "out1.png");
        assert_eq!(fs::read_to_string(&pages[1]).unwrap(), "out2.png");
        // Nothing but the pages is left.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[test]
    fn files_left_by_an_earlier_attempt_are_not_taken_for_pages() {
        let (dir, mut config, config_path) = configured();
        let folder = dir.path().join("scan");
        fs::create_dir_all(folder.join("sheet_001")).unwrap();
        fs::write(folder.join("sheet_001/out2.png"), "stale").unwrap();
        let mut run = |command: &mut Command| {
            write_batch(command, &["out1.png"]);
            exited(0, "", "")
        };

        let pages = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            &folder,
            1,
            Sides::Duplex,
        )
        .unwrap();

        assert_eq!(pages, [folder.join("page_001_A.png")]);
    }

    #[test]
    fn a_batch_of_more_than_one_sheet_is_an_error_that_keeps_every_file() {
        let (dir, mut config, config_path) = configured();
        let mut run = |command: &mut Command| {
            write_batch(command, &["out1.png", "out2.png", "out3.png"]);
            exited(0, "", "")
        };

        let error = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            dir.path(),
            1,
            Sides::Duplex,
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("one sheet"), "{error}");
        assert_eq!(
            fs::read_dir(dir.path().join("sheet_001")).unwrap().count(),
            3
        );
        assert!(!dir.path().join("page_001_A.png").exists());
    }

    #[test]
    fn a_scan_that_produces_no_file_is_an_error() {
        let (dir, mut config, config_path) = configured();
        for sides in [Sides::Simplex, Sides::Duplex] {
            let mut run = |_: &mut Command| exited(0, "", "odd driver message");
            let error = scan_sheet_with(&mut run, &mut config, &config_path, dir.path(), 1, sides)
                .unwrap_err()
                .to_string();
            assert!(error.contains("odd driver message"), "{error}");
        }
    }

    #[test]
    fn a_scanimage_that_cannot_start_is_reported_with_the_sheet_and_command() {
        let (dir, mut config, config_path) = configured();
        let mut run = |_: &mut Command| Err(io::Error::from(io::ErrorKind::NotFound));

        let error = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            dir.path(),
            3,
            Sides::Simplex,
        )
        .unwrap_err();

        let error = format!("{error:#}");
        assert!(error.contains("sheet 3"), "{error}");
        assert!(
            error.contains("--device-name=brother5:bus1;dev4"),
            "{error}"
        );
    }

    #[test]
    fn a_failed_scan_reports_what_the_scanner_said_without_retrying() {
        let (dir, mut config, config_path) = configured();
        let mut runs = 0;
        let mut run = |_: &mut Command| {
            runs += 1;
            exited(7, "", "scanimage: sane_start: Document feeder jammed\n")
        };

        let error = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            dir.path(),
            1,
            Sides::Simplex,
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("Document feeder jammed"), "{error}");
        assert_eq!(runs, 1);
    }

    const CANNOT_OPEN: &str =
        "scanimage: open of device brother5:bus1;dev4 failed: Invalid argument\n";

    fn device_arg(command: &Command) -> Option<String> {
        command
            .get_args()
            .find_map(|a| a.to_str()?.strip_prefix("--device-name="))
            .map(str::to_owned)
    }

    /// A `scanimage` that lists `listed` and can only open `attached`. Records
    /// the device of every scan it is asked for.
    fn replugged<'a>(
        listed: &'a str,
        attached: &'a str,
        tried: &'a mut Vec<String>,
    ) -> impl FnMut(&mut Command) -> io::Result<Output> + 'a {
        move |command| {
            let Some(device) = device_arg(command) else {
                return exited(0, listed, "");
            };
            tried.push(device.clone());
            if device != attached {
                return exited(1, "", CANNOT_OPEN);
            }
            fs::write(output_file(command).unwrap(), "front").unwrap();
            exited(0, "", "")
        }
    }

    #[test]
    fn a_replugged_scanner_is_found_again_and_saved() {
        let (dir, mut config, config_path) = configured();
        let listed = format!("device `brother5:bus2;dev2' is a {DS740D}\n");
        let mut tried = Vec::new();
        let mut run = replugged(&listed, "brother5:bus2;dev2", &mut tried);

        let pages = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            dir.path(),
            1,
            Sides::Simplex,
        )
        .unwrap();
        drop(run);

        assert_eq!(pages, [dir.path().join("page_001.png")]);
        assert_eq!(tried, ["brother5:bus1;dev4", "brother5:bus2;dev2"]);
        assert_eq!(config.scanner_device(), Some("brother5:bus2;dev2"));
        let saved = Config::load(&config_path).unwrap();
        assert_eq!(saved.scanner_device(), Some("brother5:bus2;dev2"));
    }

    #[test]
    fn a_scanner_that_cannot_be_found_again_is_reported_with_both_errors() {
        let (dir, mut config, config_path) = configured();
        let mut tried = Vec::new();
        let mut run = replugged("", "", &mut tried);

        let error = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            dir.path(),
            1,
            Sides::Simplex,
        )
        .unwrap_err();
        drop(run);

        let error = format!("{error:#}");
        assert!(error.contains("open of device"), "{error}");
        assert!(error.contains("was not found"), "{error}");
        assert!(error.contains("--select"), "{error}");
        assert_eq!(tried.len(), 1);
        assert_eq!(config.scanner_device(), Some("brother5:bus1;dev4"));
    }

    #[test]
    fn a_device_that_still_cannot_be_opened_is_retried_only_once() {
        let (dir, mut config, config_path) = configured();
        let listed = format!("device `brother5:bus1;dev4' is a {DS740D}\n");
        let mut tried = Vec::new();
        let mut run = replugged(&listed, "", &mut tried);

        let error = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            dir.path(),
            1,
            Sides::Simplex,
        )
        .unwrap_err();
        drop(run);

        let error = format!("{error:#}");
        assert!(error.contains("open of device"), "{error}");
        assert!(error.contains("--select"), "{error}");
        assert_eq!(tried.len(), 2);
    }

    #[test]
    fn another_failure_on_retry_is_reported_as_it_is() {
        let (dir, mut config, config_path) = configured();
        let listed = format!("device `brother5:bus2;dev2' is a {DS740D}\n");
        let mut run = |command: &mut Command| match device_arg(command).as_deref() {
            None => exited(0, &listed, ""),
            Some("brother5:bus1;dev4") => exited(1, "", CANNOT_OPEN),
            Some(_) => exited(7, "", "Document feeder out of documents"),
        };

        let error = scan_sheet_with(
            &mut run,
            &mut config,
            &config_path,
            dir.path(),
            1,
            Sides::Simplex,
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("out of documents"), "{error}");
        assert!(!error.contains("--select"), "{error}");
    }

    /// A PATH of one folder holding a `scanimage` file with the given mode.
    fn path_with_scanimage(mode: u32) -> TempDir {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("scanimage");
        fs::write(&file, "").unwrap();
        fs::set_permissions(&file, Permissions::from_mode(mode)).unwrap();
        dir
    }

    #[test]
    fn scanimage_is_found_in_any_path_folder() {
        let empty = TempDir::new().unwrap();
        let bin = path_with_scanimage(0o755);
        let path = env::join_paths([empty.path(), bin.path()]).unwrap();
        assert!(check_on_path(Some(&path)).is_ok());
    }

    #[test]
    fn a_path_without_an_executable_scanimage_is_an_error() {
        let plain = path_with_scanimage(0o644);
        for path in [None, Some(OsStr::new("")), Some(plain.path().as_os_str())] {
            let error = check_on_path(path).unwrap_err().to_string();
            assert!(error.contains("scanimage"), "{error}");
        }
    }
}
