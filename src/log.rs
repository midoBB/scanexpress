//! File logging (TRUTH.md §13).

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use tracing::Subscriber;

use crate::config::{self, Config};

/// `~/.local/state/scanexpress/scanexpress.log`, or under `XDG_STATE_HOME`.
pub fn default_path() -> Result<PathBuf> {
    let dirs = config::base_dirs()?;
    let state = dirs.state_dir().context("no state folder")?;
    Ok(state.join("scanexpress/scanexpress.log"))
}

/// Sends everything logged from now on to the file at `path`, and nothing to
/// the terminal.
pub fn init(path: &Path) -> Result<()> {
    tracing::subscriber::set_global_default(subscriber(path)?).context("cannot start logging")
}

/// Records what this run is working with.
pub fn startup(config_path: &Path, config: &Config) {
    let images = match config.images_folder() {
        Ok(folder) => folder.display().to_string(),
        Err(e) => format!("unknown ({e:#})"),
    };
    tracing::info!(
        version = %env!("CARGO_PKG_VERSION"),
        config = %config_path.display(),
        %images,
        resolution = config.resolution(),
        "scanexpress started"
    );
}

/// A subscriber that appends to the file at `path`, creating its folder.
fn subscriber(path: &Path) -> Result<impl Subscriber + Send + Sync + 'static> {
    let open = || -> Result<_> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        Ok(OpenOptions::new().create(true).append(true).open(path)?)
    };
    let file = open().with_context(|| format!("cannot open log {}", path.display()))?;
    Ok(tracing_subscriber::fmt()
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        // A failed write would otherwise be reported over the TUI.
        .log_internal_errors(false)
        .finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn an_entry_can_be_read_back_from_a_log_in_new_folders() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state/scanexpress/scanexpress.log");

        tracing::subscriber::with_default(subscriber(&path).unwrap(), || {
            tracing::info!(page = 3, "page scanned");
        });

        let log = fs::read_to_string(&path).unwrap();
        assert!(log.contains("page scanned page=3"), "{log}");
    }

    #[test]
    fn the_default_path_is_in_the_xdg_state_folder() {
        let base = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(&std::env::var_os("HOME").unwrap()).join(".local/state"));
        assert_eq!(
            default_path().unwrap(),
            base.join("scanexpress/scanexpress.log")
        );
    }

    #[test]
    fn the_startup_line_names_the_version_config_images_folder_and_resolution() {
        let dir = TempDir::new().unwrap();
        let config_path = dir.path().join("config.yaml");
        fs::write(
            &config_path,
            "images:\n  folder: /var/tmp/scans\nscan:\n  resolution: 600\n",
        )
        .unwrap();
        let config = Config::load(&config_path).unwrap();
        let path = dir.path().join("scanexpress.log");

        tracing::subscriber::with_default(subscriber(&path).unwrap(), || {
            startup(&config_path, &config);
        });

        let log = fs::read_to_string(&path).unwrap();
        assert_eq!(log.lines().count(), 1, "{log}");
        for part in [
            concat!("version=", env!("CARGO_PKG_VERSION")),
            &format!("config={}", config_path.display()),
            "images=/var/tmp/scans",
            "resolution=600",
        ] {
            assert!(log.contains(part), "no {part} in {log}");
        }
    }
}
