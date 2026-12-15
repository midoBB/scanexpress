//! Drives [`App`] on the terminal and does the work it asks for.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError, TryLockError};
use std::time::Duration;
use std::{fs, mem, panic, thread};

use anyhow::{Context, Result, anyhow};
use crossterm::event::{self, KeyEventKind};
use jiff::ZonedDateTime;
use ratatui::DefaultTerminal;

use super::pipeline::{self, Document, Job};
use super::{App, Effect, Event, Screen, view};
use crate::config::{self, Config};
use crate::ocr::Engine;
use crate::output;
use crate::scanner::{self, Scanner, Sides};

/// How long to wait for a key before looking for results and redrawing.
const TICK: Duration = Duration::from_millis(100);

/// Runs the flow of TRUTH.md §4 until the user leaves it, and then says on the
/// restored terminal where the document went. `select` asks for the scanner and
/// save folder even if they are saved. `no_ocr` leaves the pages unread for this
/// run, whatever the config says.
pub fn run(config: Config, config_path: PathBuf, select: bool, no_ocr: bool) -> Result<()> {
    let home = config::base_dirs()?.home_dir().to_owned();
    let (app, effects) = App::new(&config, select, &home);
    // The screen shows these too; printed, they stay in the scrollback.
    if let Some(lines) = &app.in_use {
        println!("{}", lines.join("\n"));
    }
    let (events, results) = mpsc::channel();
    let mut worker = Worker {
        config: Arc::new(Mutex::new(config)),
        config_path,
        events,
        placing: Arc::default(),
        document: None,
        no_ocr,
    };

    let mut terminal = open_terminal()?;
    let flow = drive(&mut terminal, app, effects, &mut worker, &results);
    ratatui::restore();
    let mut app = flow?;

    // A PDF on its way into the save folder gets there before the process ends.
    // The lock is never given back, so no other move can start.
    if matches!(worker.placing.try_lock(), Err(TryLockError::WouldBlock)) {
        println!("finishing the PDF…");
    }
    mem::forget(
        worker
            .placing
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
    );
    for event in results.try_iter() {
        app.on_event(event);
    }
    let no_text_layer = app.no_text_layer;
    match app.screen {
        Screen::Done(pdf) => {
            println!("{}", pdf.display());
            if no_text_layer {
                println!("Text recognition failed: the PDF has no text layer (see the log).");
            }
        }
        Screen::Failed(reason) => return Err(anyhow!(reason)),
        screen => {
            if let Some(document) = &worker.document {
                // A scan still running writes into the folder after we are
                // gone. Otherwise an empty one is of no use, and only an empty
                // one can be removed this way.
                let scanning = matches!(screen, Screen::Scanning { .. });
                if scanning || fs::remove_dir(&document.page_folder).is_err() {
                    println!("stopped; {}", output::kept(&document.page_folder));
                }
            }
        }
    }
    Ok(())
}

/// Takes over the terminal. A panic on this thread gives it back; one on a
/// background thread only goes to the log, as the UI carries on.
fn open_terminal() -> Result<DefaultTerminal> {
    let terminal = ratatui::try_init()
        .inspect_err(|_| ratatui::restore())
        .context("cannot use the terminal")?;
    let restore_and_report = panic::take_hook();
    let ui = thread::current().id();
    panic::set_hook(Box::new(move |info| {
        tracing::error!("{info}");
        if thread::current().id() == ui {
            restore_and_report(info);
        }
    }));
    Ok(terminal)
}

/// The screen and keyboard loop. Returns the state it was left in.
fn drive(
    terminal: &mut DefaultTerminal,
    mut app: App,
    mut effects: Vec<Effect>,
    worker: &mut Worker,
    results: &Receiver<Event>,
) -> Result<App> {
    let mut tick = 0;
    loop {
        loop {
            for effect in effects.drain(..) {
                if effect == Effect::Quit {
                    return Ok(app);
                }
                worker.perform(effect);
            }
            let Ok(result) = results.try_recv() else {
                break;
            };
            effects = app.on_event(result);
        }
        terminal.draw(|frame| view::draw(frame, &app, tick))?;
        if !event::poll(TICK)? {
            tick += 1;
        } else if let event::Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            effects = app.on_key(key);
        }
    }
}

/// The document being scanned.
struct OpenDocument {
    page_folder: PathBuf,
    jobs: Sender<Job>,
}

/// Does the [`Effect`]s; every result comes back as an [`Event`].
struct Worker {
    config: Arc<Mutex<Config>>,
    config_path: PathBuf,
    events: Sender<Event>,
    placing: Arc<Mutex<()>>,
    document: Option<OpenDocument>,
    /// Pages are not read, whatever the config says.
    no_ocr: bool,
}

impl Worker {
    fn perform(&mut self, effect: Effect) {
        match effect {
            Effect::ListScanners => self.in_background(
                || Event::Listed(scanner::list_scanners().map_err(|e| report(&e))),
                "listing the scanners crashed (see the log)".into(),
            ),
            Effect::SaveSettings { scanner, folder } => {
                let saved = self.save_settings(&scanner, &folder);
                self.send(Event::Saved(saved.map_err(|e| report(&e))));
            }
            Effect::Start => match self.start() {
                Ok(document) => self.document = Some(document),
                Err(e) => self.send(Event::Failed(report(&e))),
            },
            Effect::ScanSheet { sheet, sides } => self.scan(sheet, sides),
            Effect::Process(file) => self.hand_over(Job::Page(file)),
            Effect::Build => self.hand_over(Job::Build),
            // The loop ends on it before it gets here.
            Effect::Quit => {}
        }
    }

    fn send(&self, event: Event) {
        // The receiver outlives the loop that performs effects.
        let _ = self.events.send(event);
    }

    /// Runs `work` on its own thread, so that the keyboard stays live. `crashed`
    /// is the failure to show if it panics.
    fn in_background(&self, work: impl FnOnce() -> Event + Send + 'static, crashed: String) {
        let events = self.events.clone();
        thread::spawn(move || {
            let event = panic::catch_unwind(panic::AssertUnwindSafe(work))
                .unwrap_or(Event::Failed(crashed));
            // Nobody is listening once the user has quit.
            let _ = events.send(event);
        });
    }

    fn save_settings(&self, scanner: &Scanner, folder: &Path) -> Result<()> {
        let text = folder.to_str().context("the folder name is not UTF-8")?;
        fs::create_dir_all(folder).with_context(|| format!("cannot create {text}"))?;
        let mut config = self.config.lock().unwrap_or_else(PoisonError::into_inner);
        config.set_scanner(&scanner.device, &scanner.title);
        config.set_save_folder(text);
        config.save(&self.config_path)
    }

    /// Makes the page folder of a new document and starts its processing.
    fn start(&self) -> Result<OpenDocument> {
        let config = self.config.lock().unwrap_or_else(PoisonError::into_inner);
        let scanned = ZonedDateTime::now();
        let page_folder = config.images_folder()?.join(output::scan_name(&scanned));
        let save_folder = config.save_folder().context("no save folder is set")?;
        fs::create_dir_all(&page_folder)
            .with_context(|| format!("cannot create {}", page_folder.display()))?;
        let document = Document {
            page_folder: page_folder.clone(),
            save_folder: save_folder.to_owned(),
            dpi: config.resolution(),
            flatbed: config.scanner_device().is_some_and(scanner::is_flatbed),
            scanned,
        };
        let events = self.events.clone();
        let (ocr, languages) = (config.ocr_enabled() && !self.no_ocr, config.ocr_languages());
        let jobs = pipeline::spawn(
            document,
            move || {
                ocr.then(|| -> pipeline::Reader {
                    let mut engine = Engine::new(languages);
                    Box::new(move |page, dpi| engine.read(page, dpi))
                })
            },
            self.placing.clone(),
            move |event| {
                let _ = events.send(event);
            },
        );
        Ok(OpenDocument { page_folder, jobs })
    }

    fn scan(&self, sheet: u32, sides: Sides) {
        // Without a document, starting it has already failed.
        let Some(document) = &self.document else {
            return;
        };
        let folder = document.page_folder.clone();
        let config = self.config.clone();
        let config_path = self.config_path.clone();
        let crashed = format!("scanning crashed (see the log)\n{}", output::kept(&folder));
        let work = move || {
            let mut config = config.lock().unwrap_or_else(PoisonError::into_inner);
            let pages = scanner::scan_sheet(&mut config, &config_path, &folder, sheet, sides);
            Event::SheetScanned(
                pages.map_err(|e| format!("{}\n{}", report(&e), output::kept(&folder))),
            )
        };
        self.in_background(work, crashed);
    }

    fn hand_over(&self, job: Job) {
        // A processing thread that has gone has already said why.
        if let Some(document) = &self.document {
            let _ = document.jobs.send(job);
        }
    }
}

/// Logs a failure and words it for the screen.
fn report(error: &anyhow::Error) -> String {
    let reason = format!("{error:#}");
    tracing::error!("{reason}");
    reason
}
