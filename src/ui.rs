//! Terminal UI flow (TRUTH.md §4).
//!
//! [`App`] is the state machine: keys and the results of the background work go
//! in, the screen changes, and the work to be done comes out. It touches
//! neither the terminal nor the disk.

use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::config::Config;
use crate::rotate::Rotation;
use crate::scanner::{Scanner, Sides};

mod pipeline;
mod run;
#[cfg(test)]
mod tests;
mod view;

pub use run::run;

/// The longest page count that can be typed.
const COUNT_DIGITS: usize = 3;
const MAX_SHEETS: u32 = 999;

/// What the user is looking at.
#[derive(Debug, PartialEq, Eq)]
pub enum Screen {
    Listing,
    PickScanner {
        scanners: Vec<Scanner>,
        selected: usize,
    },
    SaveFolder {
        scanner: Scanner,
        input: TextInput,
        error: Option<String>,
    },
    PageCount {
        input: String,
    },
    Sides {
        sheets: u32,
        sides: Sides,
    },
    /// Waiting for the user to feed a sheet.
    Waiting {
        sheet: u32,
    },
    Scanning {
        sheet: u32,
    },
    /// Every sheet is in; the PDF follows the last processed page.
    Building,
    Done(PathBuf),
    Failed(String),
}

/// A scanned page and how far its processing has got.
#[derive(Debug, PartialEq, Eq)]
pub struct Page {
    pub name: String,
    pub status: Status,
}

/// The turn a page was given, or `None` when its orientation was unsure and it
/// was left as scanned.
pub type Turn = Option<Rotation>;

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Scanned,
    Rotated(Turn),
    Enhanced(Turn),
    /// Its text has been read (TRUTH.md §15).
    Read(Turn),
}

/// A result of the work asked for by an [`Effect`].
#[derive(Debug)]
pub enum Event {
    Listed(Result<Vec<Scanner>, String>),
    Saved(Result<(), String>),
    /// The page files of the sheet, in side order.
    SheetScanned(Result<Vec<PathBuf>, String>),
    /// `page` counts the [`Effect::Process`] of this document from 0.
    Rotated {
        page: usize,
        turn: Turn,
    },
    Enhanced {
        page: usize,
    },
    Read {
        page: usize,
    },
    /// OCR failed: the PDF will have no text layer.
    NoTextLayer,
    /// Where the PDF is now.
    Built(Result<PathBuf, String>),
    /// The document cannot be finished.
    Failed(String),
}

/// Work for the caller to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    ListScanners,
    /// Create the save folder and write the config.
    SaveSettings {
        scanner: Scanner,
        folder: PathBuf,
    },
    /// A new document: make the folder for its pages.
    Start,
    ScanSheet {
        sheet: u32,
        sides: Sides,
    },
    /// Rotate and enhance a page, after those asked for before it.
    Process(PathBuf),
    /// Write the PDF of all processed pages and put it in the save folder.
    Build,
    Quit,
}

pub struct App {
    pub screen: Screen,
    pub sides: Sides,
    pub sheets: u32,
    /// In scan order.
    pub pages: Vec<Page>,
    /// The scanner and folders in use, when the saved setup was taken without
    /// asking.
    pub in_use: Option<[String; 3]>,
    /// OCR failed, so the PDF has no text layer.
    pub no_text_layer: bool,
    home: PathBuf,
    save_folder: String,
}

impl App {
    /// Starts at the page count when the saved setup can be used, and at the
    /// scanner list when it cannot or `select` asks to choose again.
    pub fn new(config: &Config, select: bool, home: &Path) -> (Self, Vec<Effect>) {
        let skip = config.is_valid() && !select;
        let (screen, effects) = if skip {
            (page_count_screen(), Vec::new())
        } else {
            (Screen::Listing, vec![Effect::ListScanners])
        };
        let save_folder = config.save_folder().unwrap_or(home);
        let app = Self {
            screen,
            sides: Sides::Simplex,
            sheets: 1,
            pages: Vec::new(),
            in_use: skip.then(|| in_use(config)).flatten(),
            no_text_layer: false,
            home: home.to_owned(),
            save_folder: save_folder.display().to_string(),
        };
        (app, effects)
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let ctrl_c =
            key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl_c || key.code == KeyCode::Esc {
            return vec![Effect::Quit];
        }
        match &mut self.screen {
            Screen::PickScanner { scanners, selected } => match key.code {
                KeyCode::Up | KeyCode::Char('k') => *selected = selected.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => {
                    *selected = (*selected + 1).min(scanners.len() - 1);
                }
                KeyCode::Enter => {
                    self.screen = Screen::SaveFolder {
                        scanner: scanners.swap_remove(*selected),
                        input: TextInput::new(self.save_folder.clone()),
                        error: None,
                    };
                }
                _ => {}
            },
            Screen::SaveFolder {
                scanner,
                input,
                error,
            } => match key.code {
                KeyCode::Enter => match folder_path(input.text(), &self.home) {
                    Ok(folder) => {
                        return vec![Effect::SaveSettings {
                            scanner: scanner.clone(),
                            folder,
                        }];
                    }
                    Err(e) => *error = Some(e),
                },
                code => input.on_key(code),
            },
            Screen::PageCount { input } => match key.code {
                KeyCode::Up | KeyCode::Left | KeyCode::Char('k' | 'p') => {
                    *input = (sheet_count(input) + 1).min(MAX_SHEETS).to_string();
                }
                KeyCode::Down | KeyCode::Right | KeyCode::Char('j' | 'n') => {
                    *input = (sheet_count(input) - 1).max(1).to_string();
                }
                KeyCode::Char(c) if input.chars().count() < COUNT_DIGITS => input.push(c),
                KeyCode::Backspace => {
                    input.pop();
                }
                KeyCode::Enter => {
                    self.screen = Screen::Sides {
                        sheets: sheet_count(input),
                        sides: Sides::Simplex,
                    };
                }
                _ => {}
            },
            Screen::Sides { sheets, sides } => match key.code {
                KeyCode::Char('y' | 'Y') => *sides = Sides::Duplex,
                KeyCode::Char('n' | 'N') => *sides = Sides::Simplex,
                KeyCode::Enter => {
                    (self.sheets, self.sides) = (*sheets, *sides);
                    self.screen = Screen::Waiting { sheet: 1 };
                    return vec![Effect::Start];
                }
                _ => {}
            },
            Screen::Waiting { sheet } if key.code == KeyCode::Enter => {
                let sheet = *sheet;
                self.screen = Screen::Scanning { sheet };
                return vec![Effect::ScanSheet {
                    sheet,
                    sides: self.sides,
                }];
            }
            _ => {}
        }
        Vec::new()
    }

    pub fn on_event(&mut self, event: Event) -> Vec<Effect> {
        // Nothing that arrives late may hide the first failure.
        if matches!(self.screen, Screen::Failed(_)) {
            return Vec::new();
        }
        match event {
            Event::Listed(Ok(scanners)) => {
                self.screen = Screen::PickScanner {
                    scanners,
                    selected: 0,
                };
            }
            Event::Listed(Err(reason)) => return self.fail(reason),
            Event::Saved(result) => match result {
                Ok(()) => self.screen = page_count_screen(),
                Err(reason) => {
                    if let Screen::SaveFolder { error, .. } = &mut self.screen {
                        *error = Some(reason);
                    }
                }
            },
            Event::SheetScanned(Ok(files)) => return self.on_sheet(files),
            Event::Rotated { page, turn } => self.set_status(page, Status::Rotated(turn)),
            Event::Enhanced { page } => {
                if let Some(&Status::Rotated(turn)) = self.pages.get(page).map(|p| &p.status) {
                    self.set_status(page, Status::Enhanced(turn));
                }
            }
            Event::Read { page } => {
                if let Some(&Status::Enhanced(turn)) = self.pages.get(page).map(|p| &p.status) {
                    self.set_status(page, Status::Read(turn));
                }
            }
            Event::NoTextLayer => self.no_text_layer = true,
            Event::Built(Ok(pdf)) => {
                self.screen = Screen::Done(pdf);
                return vec![Effect::Quit];
            }
            Event::SheetScanned(Err(reason))
            | Event::Built(Err(reason))
            | Event::Failed(reason) => return self.fail(reason),
        }
        Vec::new()
    }

    /// Shows the failure and ends the flow: the caller reports it on the
    /// restored terminal.
    fn fail(&mut self, reason: String) -> Vec<Effect> {
        self.screen = Screen::Failed(reason);
        vec![Effect::Quit]
    }

    /// Takes the pages of a scanned sheet and moves on.
    fn on_sheet(&mut self, files: Vec<PathBuf>) -> Vec<Effect> {
        let Screen::Scanning { sheet } = self.screen else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        for file in files {
            let name = file.file_stem().unwrap_or_default();
            self.pages.push(Page {
                name: name.to_string_lossy().into_owned(),
                status: Status::Scanned,
            });
            effects.push(Effect::Process(file));
        }
        if sheet < self.sheets {
            self.screen = Screen::Waiting { sheet: sheet + 1 };
        } else {
            self.screen = Screen::Building;
            effects.push(Effect::Build);
        }
        effects
    }

    fn set_status(&mut self, page: usize, status: Status) {
        if let Some(page) = self.pages.get_mut(page) {
            page.status = status;
        }
    }
}

fn in_use(config: &Config) -> Option<[String; 3]> {
    Some([
        format!("Scanner: {}", config.scanner_title()?),
        format!("Save folder: {}", config.save_folder()?.display()),
        format!("Images folder: {}", config.images_folder().ok()?.display()),
    ])
}

fn page_count_screen() -> Screen {
    // Nothing typed stands for the default of 1, so a first digit replaces it.
    Screen::PageCount {
        input: String::new(),
    }
}

/// The number of sheets the typed text stands for: 1 if it is not a count.
fn sheet_count(input: &str) -> u32 {
    input.parse().ok().filter(|&n| n > 0).unwrap_or(1)
}

/// The folder the typed text names, as an absolute path.
fn folder_path(text: &str, home: &Path) -> Result<PathBuf, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("enter a folder".into());
    }
    let path = match text.strip_prefix('~') {
        Some("") => home.to_owned(),
        Some(rest) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => PathBuf::from(text),
    };
    std::path::absolute(path).map_err(|e| e.to_string())
}

/// A line of text being edited.
#[derive(Debug, PartialEq, Eq)]
pub struct TextInput {
    text: String,
    /// In characters from the start.
    cursor: usize,
}

impl TextInput {
    fn new(text: String) -> Self {
        let cursor = text.chars().count();
        Self { text, cursor }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text before and from the cursor.
    pub fn split(&self) -> (&str, &str) {
        self.text.split_at(self.offset(self.cursor))
    }

    fn offset(&self, cursor: usize) -> usize {
        self.text
            .char_indices()
            .nth(cursor)
            .map_or(self.text.len(), |(offset, _)| offset)
    }

    fn on_key(&mut self, code: KeyCode) {
        let length = self.text.chars().count();
        match code {
            KeyCode::Char(c) => {
                self.text.insert(self.offset(self.cursor), c);
                self.cursor += 1;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.offset(self.cursor));
            }
            KeyCode::Delete if self.cursor < length => {
                self.text.remove(self.offset(self.cursor));
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(length),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = length,
            _ => {}
        }
    }
}
