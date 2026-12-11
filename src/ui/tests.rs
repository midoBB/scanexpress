use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;

use super::*;

const HOME: &str = "/home/someone";

fn scanner(n: u32) -> Scanner {
    Scanner {
        device: format!("brother5:bus1;dev{n}"),
        title: format!("Scanner {n}"),
    }
}

/// A config with a scanner and a save folder that exists.
fn saved() -> (TempDir, Config) {
    let dir = TempDir::new().unwrap();
    let mut config = Config::load(&dir.path().join("config.yaml")).unwrap();
    config.set_scanner("brother5:bus1;dev4", "Scanner 4");
    config.set_save_folder(dir.path().to_str().unwrap());
    (dir, config)
}

fn unset() -> Config {
    Config::load(Path::new("/nonexistent/config.yaml")).unwrap()
}

fn press(app: &mut App, code: KeyCode) -> Vec<Effect> {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

#[test]
fn a_saved_setup_goes_straight_to_the_page_count() {
    let (_dir, config) = saved();

    let (app, effects) = App::new(&config, false, Path::new(HOME));

    assert!(effects.is_empty());
    assert_eq!(app.screen, page_count_screen());
}

/// The screen as text.
fn shown(app: &App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(200, 20)).unwrap();
    terminal.draw(|frame| view::draw(frame, app, 0)).unwrap();
    let cells = terminal.backend().buffer().content();
    cells.iter().map(|cell| cell.symbol()).collect()
}

#[test]
fn skipping_the_selection_shows_what_is_in_use() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("config.yaml");
    std::fs::write(&path, "images:\n  folder: /var/tmp/scans\n").unwrap();
    let mut config = Config::load(&path).unwrap();
    config.set_scanner("brother5:bus1;dev4", "Scanner 4");
    config.set_save_folder(dir.path().to_str().unwrap());
    let (app, _) = App::new(&config, false, Path::new(HOME));

    let screen = shown(&app);
    for line in [
        "Scanner: Scanner 4".to_owned(),
        format!("Save folder: {}", dir.path().display()),
        "Images folder: /var/tmp/scans".to_owned(),
    ] {
        assert!(screen.contains(&line), "no {line} in {screen}");
    }
}

#[test]
fn select_or_an_incomplete_setup_lists_the_scanners() {
    let (_dir, config) = saved();
    for (config, select) in [(&config, true), (&unset(), false)] {
        let (app, effects) = App::new(config, select, Path::new(HOME));

        assert_eq!(effects, [Effect::ListScanners]);
        assert_eq!(app.screen, Screen::Listing);
    }
}

#[test]
fn finding_no_scanner_quits_with_the_reason() {
    let (mut app, _) = App::new(&unset(), false, Path::new(HOME));

    let effects = app.on_event(Event::Listed(Err("no scanners found".into())));

    assert_eq!(effects, [Effect::Quit]);
    assert_eq!(app.screen, Screen::Failed("no scanners found".into()));
}

/// Past the scanner list, on the save folder of the second scanner.
fn picked() -> App {
    let (mut app, _) = App::new(&unset(), false, Path::new(HOME));
    app.on_event(Event::Listed(Ok(vec![scanner(1), scanner(2)])));
    // The selection stops at both ends of the list.
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    app
}

fn clear(app: &mut App) {
    press(app, KeyCode::End);
    for _ in 0..100 {
        press(app, KeyCode::Backspace);
    }
}

#[test]
fn the_picked_scanner_and_the_edited_folder_are_saved() {
    let mut app = picked();
    // The home folder is offered, to be edited.
    typed(&mut app, "/scanz");
    press(&mut app, KeyCode::Backspace);
    typed(&mut app, "s");
    press(&mut app, KeyCode::Left);
    typed(&mut app, "n");

    let effects = press(&mut app, KeyCode::Enter);

    assert_eq!(
        effects,
        [Effect::SaveSettings {
            scanner: scanner(2),
            folder: PathBuf::from("/home/someone/scanns"),
        }]
    );
    app.on_event(Event::Saved(Ok(())));
    assert_eq!(app.screen, page_count_screen());
}

#[test]
fn a_leading_tilde_is_the_home_folder() {
    let mut app = picked();
    clear(&mut app);
    typed(&mut app, "~/inbox");

    let effects = press(&mut app, KeyCode::Enter);

    assert!(matches!(
        &effects[..],
        [Effect::SaveSettings { folder, .. }] if folder == Path::new("/home/someone/inbox")
    ));
}

#[test]
fn a_folder_that_is_blank_or_cannot_be_saved_is_asked_again() {
    let mut app = picked();
    clear(&mut app);
    assert!(press(&mut app, KeyCode::Enter).is_empty());
    assert!(matches!(
        app.screen,
        Screen::SaveFolder { error: Some(_), .. }
    ));

    typed(&mut app, "/root/scans");
    press(&mut app, KeyCode::Enter);
    app.on_event(Event::Saved(Err("permission denied".into())));

    let Screen::SaveFolder { input, error, .. } = &app.screen else {
        panic!("{:?}", app.screen);
    };
    assert_eq!(input.text(), "/root/scans");
    assert_eq!(error.as_deref(), Some("permission denied"));
}

fn at_page_count() -> App {
    let (_dir, config) = saved();
    App::new(&config, false, Path::new(HOME)).0
}

fn page_count(app: &App) -> &str {
    let Screen::PageCount { input } = &app.screen else {
        panic!("{:?}", app.screen);
    };
    input
}

#[test]
fn arrows_and_letters_step_the_page_count_but_not_below_one() {
    let mut app = at_page_count();
    for up in [
        KeyCode::Up,
        KeyCode::Left,
        KeyCode::Char('k'),
        KeyCode::Char('p'),
    ] {
        press(&mut app, up);
    }
    assert_eq!(page_count(&app), "5");
    for down in [
        KeyCode::Down,
        KeyCode::Right,
        KeyCode::Char('j'),
        KeyCode::Char('n'),
    ] {
        press(&mut app, down);
    }
    assert_eq!(page_count(&app), "1");
    press(&mut app, KeyCode::Down);
    assert_eq!(page_count(&app), "1");
}

#[test]
fn typing_a_count_replaces_the_default() {
    let mut app = at_page_count();
    typed(&mut app, "3");
    press(&mut app, KeyCode::Enter);

    assert!(
        matches!(app.screen, Screen::Sides { sheets: 3, .. }),
        "{:?}",
        app.screen
    );
}

#[test]
fn a_typed_page_count_is_used_and_an_invalid_one_means_one() {
    for (typed_in, sheets) in [("12", 12), ("", 1), ("0", 1), ("x", 1)] {
        let mut app = at_page_count();
        typed(&mut app, typed_in);
        press(&mut app, KeyCode::Enter);

        let expected = Screen::Sides {
            sheets,
            sides: Sides::Simplex,
        };
        assert_eq!(app.screen, expected, "typed {typed_in:?}");
    }
}

#[test]
fn y_and_n_choose_the_sides_and_enter_starts_the_scan() {
    for (keys, sides) in [
        ("", Sides::Simplex),
        ("y", Sides::Duplex),
        ("yn", Sides::Simplex),
    ] {
        let mut app = at_page_count();
        press(&mut app, KeyCode::Enter);
        typed(&mut app, keys);

        let effects = press(&mut app, KeyCode::Enter);

        assert_eq!(effects, [Effect::Start], "pressed {keys:?}");
        assert_eq!(app.screen, Screen::Waiting { sheet: 1 });
        assert_eq!(app.sides, sides, "pressed {keys:?}");
    }
}

/// Started on `sheets` sheets, waiting for the first one.
fn scanning_started(sheets: u32, duplex: bool) -> App {
    let mut app = at_page_count();
    typed(&mut app, &sheets.to_string());
    press(&mut app, KeyCode::Enter);
    if duplex {
        press(&mut app, KeyCode::Char('y'));
    }
    press(&mut app, KeyCode::Enter);
    app
}

fn scanned(app: &mut App, files: &[&str]) -> Vec<Effect> {
    let files = files.iter().map(|f| Path::new("/pages").join(f)).collect();
    app.on_event(Event::SheetScanned(Ok(files)))
}

fn process(file: &str) -> Effect {
    Effect::Process(Path::new("/pages").join(file))
}

#[test]
fn each_sheet_waits_for_enter_and_is_processed_while_the_next_is_fed() {
    let mut app = scanning_started(2, true);

    let effects = press(&mut app, KeyCode::Enter);
    assert_eq!(
        effects,
        [Effect::ScanSheet {
            sheet: 1,
            sides: Sides::Duplex
        }]
    );
    assert_eq!(app.screen, Screen::Scanning { sheet: 1 });
    // A second Enter does not start a second scan.
    assert!(press(&mut app, KeyCode::Enter).is_empty());

    let effects = scanned(&mut app, &["page_001_A.png", "page_001_B.png"]);
    assert_eq!(
        effects,
        [process("page_001_A.png"), process("page_001_B.png")]
    );
    assert_eq!(app.screen, Screen::Waiting { sheet: 2 });

    press(&mut app, KeyCode::Enter);
    let effects = scanned(&mut app, &["page_002_A.png", "page_002_B.png"]);
    assert_eq!(
        effects,
        [
            process("page_002_A.png"),
            process("page_002_B.png"),
            Effect::Build
        ]
    );
    assert_eq!(app.screen, Screen::Building);

    // Finishing closes the flow on its own; no Enter is waited for.
    let effects = app.on_event(Event::Built(Ok("/inbox/scan.pdf".into())));
    assert_eq!(effects, [Effect::Quit]);
    assert_eq!(app.screen, Screen::Done("/inbox/scan.pdf".into()));
}

#[test]
fn a_page_whose_text_was_read_says_so_and_a_failure_is_kept_for_the_end() {
    let mut app = scanning_started(1, false);
    press(&mut app, KeyCode::Enter);
    scanned(&mut app, &["page_001.png"]);
    app.on_event(Event::Rotated {
        page: 0,
        turn: Some(Rotation::None),
    });
    app.on_event(Event::Enhanced { page: 0 });
    app.on_event(Event::Read { page: 0 });
    assert_eq!(app.pages[0].status, Status::Read(Some(Rotation::None)));

    app.on_event(Event::NoTextLayer);
    let effects = app.on_event(Event::Built(Ok("/inbox/scan.pdf".into())));

    assert_eq!(effects, [Effect::Quit]);
    assert!(matches!(app.screen, Screen::Done(_)));
    assert!(app.no_text_layer);
}

#[test]
fn every_page_shows_how_far_it_has_got() {
    let mut app = scanning_started(2, false);
    press(&mut app, KeyCode::Enter);
    scanned(&mut app, &["page_001.png"]);
    press(&mut app, KeyCode::Enter);

    // Page 1 is processed while sheet 2 is being scanned.
    app.on_event(Event::Rotated {
        page: 0,
        turn: Some(Rotation::Half),
    });
    scanned(&mut app, &["page_002.png"]);
    app.on_event(Event::Enhanced { page: 0 });
    app.on_event(Event::Rotated {
        page: 1,
        turn: None,
    });

    assert_eq!(
        app.pages,
        [
            Page {
                name: "page_001".into(),
                status: Status::Enhanced(Some(Rotation::Half)),
            },
            Page {
                name: "page_002".into(),
                status: Status::Rotated(None),
            },
        ]
    );
}

#[test]
fn a_failure_is_shown_and_later_results_do_not_hide_it() {
    let scan = Event::SheetScanned(Err("feeder jammed".into()));
    let background = Event::Failed("feeder jammed".into());
    let build = Event::Built(Err("feeder jammed".into()));
    for failure in [scan, background, build] {
        let mut app = scanning_started(2, false);
        press(&mut app, KeyCode::Enter);

        // A failure closes the flow on its own, and stays the result.
        assert_eq!(app.on_event(failure), [Effect::Quit]);
        let effects = scanned(&mut app, &["page_001.png"]);

        assert!(effects.is_empty());
        assert_eq!(app.screen, Screen::Failed("feeder jammed".into()));
    }
}

#[test]
fn escape_and_ctrl_c_quit_from_every_screen() {
    let screens: [fn() -> App; 9] = [
        || App::new(&unset(), false, Path::new(HOME)).0,
        || {
            let mut app = App::new(&unset(), false, Path::new(HOME)).0;
            app.on_event(Event::Listed(Ok(vec![scanner(1)])));
            app
        },
        picked,
        at_page_count,
        || {
            let mut app = at_page_count();
            press(&mut app, KeyCode::Enter);
            app
        },
        || scanning_started(1, false),
        || {
            let mut app = scanning_started(1, false);
            press(&mut app, KeyCode::Enter);
            app
        },
        || {
            let mut app = scanning_started(1, false);
            press(&mut app, KeyCode::Enter);
            scanned(&mut app, &["page_001.png"]);
            app
        },
        || {
            let mut app = scanning_started(1, false);
            app.on_event(Event::Failed("broken".into()));
            app
        },
    ];
    for screen in screens {
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        for key in [ctrl_c, esc] {
            let mut app = screen();
            assert_eq!(app.on_key(key), [Effect::Quit], "{:?}", app.screen);
        }
    }
}
