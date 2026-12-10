//! Scanner discovery and page acquisition (TRUTH.md §5).

use std::env;
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// A scanner as `scanimage -L` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scanner {
    /// SANE device name, e.g. `brother5:bus1;dev4`.
    pub device: String,
    /// Model description; empty when `scanimage` gives none.
    pub title: String,
}

/// Fails with a clear message when `scanimage` cannot be run.
pub fn check_scanimage() -> Result<()> {
    check_on_path(env::var_os("PATH").as_deref())
}

/// The attached scanners; finding none is an error.
pub fn list_scanners() -> Result<Vec<Scanner>> {
    let listed = scanimage_list()?;
    if listed.is_empty() {
        bail!("no scanners found; check that the scanner is plugged in and turned on");
    }
    Ok(listed)
}

/// Finds the saved scanner among those attached now.
pub fn resolve_device(saved_device: &str, saved_title: &str) -> Result<Scanner> {
    resolve(&scanimage_list()?, saved_device, saved_title)
}

fn scanimage_list() -> Result<Vec<Scanner>> {
    let output = Command::new("scanimage")
        .arg("-L")
        .output()
        .context("cannot run scanimage -L")?;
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
    use std::fs::{self, Permissions};
    use tempfile::TempDir;

    fn scanner(device: &str, title: &str) -> Scanner {
        Scanner {
            device: device.to_owned(),
            title: title.to_owned(),
        }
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
