//! Configuration file (TRUTH.md §12).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use directories::BaseDirs;
use serde_yaml::{Mapping, Value};

use crate::ocr::Model;

const DEFAULT_RESOLUTION: u32 = 300;
const DEFAULT_LANGUAGES: [Model; 2] = [Model::French, Model::Arabic];

/// The config file, kept as the whole YAML document so that unknown keys
/// survive a save.
pub struct Config {
    doc: Mapping,
}

impl Config {
    /// `~/.config/scanexpress/config.yaml`, or under `XDG_CONFIG_HOME`.
    pub fn default_path() -> Result<PathBuf> {
        Ok(base_dirs()?.config_dir().join("scanexpress/config.yaml"))
    }

    /// A missing or empty file gives an empty config.
    pub fn load(path: &Path) -> Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e).context(format!("cannot read {}", path.display())),
        };
        let doc = serde_yaml::from_str::<Option<Mapping>>(&text)
            .with_context(|| format!("invalid config {}", path.display()))?
            .unwrap_or_default();
        let config = Self { doc };
        config
            .explicit_resolution()
            .with_context(|| format!("invalid config {}", path.display()))?;
        config
            .explicit_ocr()
            .with_context(|| format!("invalid config {}", path.display()))?;
        Ok(config)
    }

    /// Whether there is enough to scan without asking: a scanner and an
    /// existing save folder.
    pub fn is_valid(&self) -> bool {
        self.scanner_device().is_some()
            && self.scanner_title().is_some()
            && self.save_folder().is_some_and(Path::is_dir)
    }

    /// Writes the file, creating its folder. Only keys that were loaded or
    /// set are written, never defaults.
    pub fn save(&self, path: &Path) -> Result<()> {
        let write = || -> Result<()> {
            create_parent_folder(path)?;
            fs::write(path, serde_yaml::to_string(&self.doc)?)?;
            Ok(())
        };
        write().with_context(|| format!("cannot save {}", path.display()))
    }

    pub fn set_scanner(&mut self, device: &str, title: &str) {
        self.set_text("scanner", "device", device);
        self.set_text("scanner", "title", title);
    }

    pub fn set_save_folder(&mut self, folder: &str) {
        self.set_text("save", "folder", folder);
    }

    pub fn scanner_device(&self) -> Option<&str> {
        self.text("scanner", "device")
    }

    pub fn scanner_title(&self) -> Option<&str> {
        self.text("scanner", "title")
    }

    pub fn save_folder(&self) -> Option<&Path> {
        self.text("save", "folder").map(Path::new)
    }

    /// Fails only if the key is unset and there is no home folder to put the
    /// default in.
    pub fn images_folder(&self) -> Result<PathBuf> {
        if let Some(folder) = self.text("images", "folder") {
            return Ok(folder.into());
        }
        Ok(base_dirs()?.cache_dir().join("scanexpress"))
    }

    /// Scan resolution in dpi.
    pub fn resolution(&self) -> u32 {
        self.explicit_resolution()
            .ok()
            .flatten()
            .unwrap_or(DEFAULT_RESOLUTION)
    }

    /// `scan.resolution` if set, or an error if it is unusable.
    fn explicit_resolution(&self) -> Result<Option<u32>> {
        let value = self.doc.get("scan").and_then(|scan| scan.get("resolution"));
        let Some(value) = value.filter(|v| !v.is_null()) else {
            return Ok(None);
        };
        let dpi = value.as_u64().and_then(|n| u32::try_from(n).ok());
        dpi.filter(|&n| n > 0)
            .map(Some)
            .context("scan.resolution must be a positive number")
    }

    /// Whether pages are read for a text layer (§15). On unless `ocr.enabled`
    /// is false.
    pub fn ocr_enabled(&self) -> bool {
        self.explicit_ocr().ok().is_some_and(|(enabled, _)| enabled)
    }

    /// The languages to read, in order of preference.
    pub fn ocr_languages(&self) -> Vec<Model> {
        self.explicit_ocr()
            .ok()
            .map_or_else(|| DEFAULT_LANGUAGES.to_vec(), |(_, languages)| languages)
    }

    /// `ocr.enabled` and `ocr.languages`, or an error if either is unusable.
    fn explicit_ocr(&self) -> Result<(bool, Vec<Model>)> {
        let section = self.doc.get("ocr").filter(|v| !v.is_null());
        let value = |key: &str| {
            section
                .and_then(|ocr| ocr.get(key))
                .filter(|v| !v.is_null())
        };
        let enabled = match value("enabled") {
            None => true,
            Some(v) => v.as_bool().context("ocr.enabled must be true or false")?,
        };
        let Some(codes) = value("languages") else {
            return Ok((enabled, DEFAULT_LANGUAGES.to_vec()));
        };
        let codes = codes
            .as_sequence()
            .context("ocr.languages must be a list such as [fr, ar]")?;
        let codes: Vec<&str> = codes.iter().map(|c| c.as_str().unwrap_or("")).collect();
        Ok((enabled, parse_languages("ocr.languages", &codes)?))
    }

    /// A non-empty string at `section.key`.
    fn text(&self, section: &str, key: &str) -> Option<&str> {
        let value = self.doc.get(section)?.get(key)?.as_str()?;
        Some(value).filter(|v| !v.is_empty())
    }

    fn set_text(&mut self, section: &str, key: &str, value: &str) {
        let entry = self.doc.entry(section.into()).or_insert(Value::Null);
        if !entry.is_mapping() {
            *entry = Value::Mapping(Mapping::new());
        }
        if let Value::Mapping(map) = entry {
            map.insert(key.into(), value.into());
        }
    }
}

/// The languages named by `codes` ("fr", "ar"), in order. `what` names the
/// setting for the error messages.
pub fn parse_languages(what: &str, codes: &[&str]) -> Result<Vec<Model>> {
    let mut languages = Vec::new();
    for code in codes {
        let language = match *code {
            "fr" => Model::French,
            "ar" => Model::Arabic,
            _ => anyhow::bail!("{what} holds only fr and ar"),
        };
        anyhow::ensure!(!languages.contains(&language), "{what} repeats a language");
        languages.push(language);
    }
    anyhow::ensure!(!languages.is_empty(), "{what} must not be empty");
    Ok(languages)
}

pub fn base_dirs() -> Result<BaseDirs> {
    BaseDirs::new().context("no home folder")
}

/// Creates the folder that the file at `path` goes in.
pub fn create_parent_folder(path: &Path) -> std::io::Result<()> {
    match path.parent() {
        Some(folder) => fs::create_dir_all(folder),
        None => Ok(()),
    }
}

/// An XDG base folder as the specification defines it.
#[cfg(test)]
pub fn xdg_dir(variable: &str, home_fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(&std::env::var_os("HOME").unwrap()).join(home_fallback))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// The shape the Go version writes (keys sorted, 4-space indent).
    const GO_FILE: &str = "\
llm:
    api_key: not-a-real-key
    model: gemini-3.5-flash
save:
    folder: /home/user/Documents/Inbox
scanner:
    device: brother5:bus2;dev2
    title: Brother DS-740D USB scanner
";

    fn config_file(content: &str) -> (TempDir, PathBuf) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.yaml");
        fs::write(&path, content).unwrap();
        (dir, path)
    }

    #[test]
    fn loads_a_file_written_by_the_go_version() {
        let (_dir, path) = config_file(GO_FILE);
        let config = Config::load(&path).unwrap();
        assert_eq!(config.scanner_device(), Some("brother5:bus2;dev2"));
        assert_eq!(config.scanner_title(), Some("Brother DS-740D USB scanner"));
        assert_eq!(
            config.save_folder(),
            Some(Path::new("/home/user/Documents/Inbox"))
        );
    }

    #[test]
    fn absent_optional_keys_take_their_defaults() {
        let (_dir, path) = config_file(GO_FILE);
        let config = Config::load(&path).unwrap();
        assert_eq!(config.resolution(), 300);
        let cache = xdg_dir("XDG_CACHE_HOME", ".cache");
        assert_eq!(config.images_folder().unwrap(), cache.join("scanexpress"));
    }

    #[test]
    fn explicit_optional_keys_override_the_defaults() {
        let (_dir, path) =
            config_file("images:\n  folder: /var/tmp/scanexpress\nscan:\n  resolution: 600\n");
        let config = Config::load(&path).unwrap();
        assert_eq!(config.resolution(), 600);
        assert_eq!(
            config.images_folder().unwrap(),
            Path::new("/var/tmp/scanexpress")
        );
    }

    #[test]
    fn ocr_is_on_by_default_and_reads_french_then_arabic() {
        let (_dir, path) = config_file(GO_FILE);
        let config = Config::load(&path).unwrap();
        assert!(config.ocr_enabled());
        assert_eq!(config.ocr_languages(), [Model::French, Model::Arabic]);
        let (_dir, path) = config_file("ocr:\n  enabled: false\n");
        assert!(!Config::load(&path).unwrap().ocr_enabled());
    }

    #[test]
    fn ocr_keys_override_the_defaults() {
        let (_dir, path) = config_file("ocr:\n  enabled: true\n  languages: [ar, fr]\n");
        let config = Config::load(&path).unwrap();
        assert!(config.ocr_enabled());
        assert_eq!(config.ocr_languages(), [Model::Arabic, Model::French]);
    }

    #[test]
    fn rejects_ocr_keys_it_cannot_use() {
        for bad in [
            "enabled: sometimes",
            "languages: []",
            "languages: [fr, de]",
            "languages: [fr, fr]",
            "languages: fr",
        ] {
            let (_dir, path) = config_file(&format!("ocr:\n  {bad}\n"));
            assert!(Config::load(&path).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn a_blank_resolution_takes_the_default() {
        let (_dir, path) = config_file("scan:\n  resolution:\n");
        assert_eq!(Config::load(&path).unwrap().resolution(), 300);
    }

    #[test]
    fn rejects_a_resolution_that_is_not_a_positive_number() {
        for bad in ["high", "0", "-300"] {
            let (_dir, path) = config_file(&format!("scan:\n  resolution: {bad}\n"));
            assert!(Config::load(&path).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn saving_keeps_unknown_keys_and_writes_no_defaults() {
        let (_dir, path) = config_file(&format!("{GO_FILE}    note: kept\n"));
        let mut config = Config::load(&path).unwrap();
        config.set_scanner("brother5:bus3;dev4", "Brother DS-740D USB scanner");
        config.set_save_folder("/home/user/Scans");
        config.save(&path).unwrap();

        let saved = fs::read_to_string(&path).unwrap();
        let saved: serde_yaml::Value = serde_yaml::from_str(&saved).unwrap();
        let expected: serde_yaml::Value = serde_yaml::from_str(
            "
llm:
  api_key: not-a-real-key
  model: gemini-3.5-flash
save:
  folder: /home/user/Scans
scanner:
  device: brother5:bus3;dev4
  title: Brother DS-740D USB scanner
  note: kept
",
        )
        .unwrap();
        assert_eq!(saved, expected);
    }

    #[test]
    fn first_run_saves_into_a_folder_that_does_not_exist_yet() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("scanexpress/config.yaml");
        let mut config = Config::load(&path).unwrap();
        config.set_scanner("dev", "title");
        config.set_save_folder("/home/user/Scans");
        config.save(&path).unwrap();

        let reloaded = Config::load(&path).unwrap();
        assert_eq!(reloaded.scanner_device(), Some("dev"));
        assert_eq!(reloaded.scanner_title(), Some("title"));
        assert_eq!(reloaded.save_folder(), Some(Path::new("/home/user/Scans")));
    }

    #[test]
    fn an_empty_file_or_empty_section_loads_and_can_be_saved() {
        for content in ["", "scanner:\n"] {
            let (_dir, path) = config_file(content);
            let mut config = Config::load(&path).unwrap();
            assert_eq!(config.scanner_device(), None);
            config.set_scanner("dev", "title");
            assert_eq!(config.scanner_device(), Some("dev"));
        }
    }

    #[test]
    fn a_broken_file_is_an_error_not_an_empty_config() {
        let (_dir, path) = config_file("scanner: [unclosed\n");
        assert!(Config::load(&path).is_err());
    }

    #[test]
    fn valid_only_with_device_title_and_an_existing_save_folder() {
        let dir = TempDir::new().unwrap();
        let folder = dir.path().to_str().unwrap();
        let file = dir.path().join("a-file");
        fs::write(&file, "").unwrap();
        let missing = dir.path().join("missing");

        let valid = |device: &str, title: &str, save: &str| {
            let mut config = Config::load(&dir.path().join("config.yaml")).unwrap();
            config.set_scanner(device, title);
            config.set_save_folder(save);
            config.is_valid()
        };

        assert!(valid("dev", "title", folder));
        assert!(!valid("", "title", folder));
        assert!(!valid("dev", "", folder));
        assert!(!valid("dev", "title", ""));
        assert!(!valid("dev", "title", missing.to_str().unwrap()));
        assert!(!valid("dev", "title", file.to_str().unwrap()));
    }

    #[test]
    fn the_default_path_is_in_the_xdg_config_folder() {
        let base = xdg_dir("XDG_CONFIG_HOME", ".config");
        assert_eq!(
            Config::default_path().unwrap(),
            base.join("scanexpress/config.yaml")
        );
    }
}
