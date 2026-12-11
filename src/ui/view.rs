//! What each screen of [`App`] looks like.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::{App, Page, Screen, Status, TextInput, Turn};
use crate::rotate::Rotation;
use crate::scanner::Sides;

const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// `tick` advances the spinner.
pub fn draw(frame: &mut Frame, app: &App, tick: usize) {
    let [title, body, hint] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    frame.render_widget(Line::from("ScanExpress".bold()), title);
    frame.render_widget(Line::from("Esc quits".dim()), hint);

    let prompt = prompt(app, SPINNER[tick % SPINNER.len()]);
    // The rows the prompt takes once wrapped, and one to set the pages apart.
    let width = usize::from(body.width.max(1));
    let rows: usize = prompt
        .iter()
        .map(|l| l.width().div_ceil(width).max(1))
        .sum();
    // A failure gets all the room there is.
    let pages_shown = !app.pages.is_empty() && !matches!(app.screen, Screen::Failed(_));
    let height = if pages_shown {
        Constraint::Length(u16::try_from(rows + 1).unwrap_or(u16::MAX))
    } else {
        Constraint::Min(0)
    };
    let [top, list] = Layout::vertical([height, Constraint::Min(0)]).areas(body);
    frame.render_widget(Paragraph::new(prompt).wrap(Wrap { trim: false }), top);
    if pages_shown {
        // When they do not all fit, the latest ones matter.
        let first = app.pages.len().saturating_sub(usize::from(list.height));
        let lines: Vec<Line> = app.pages[first..].iter().map(page_line).collect();
        frame.render_widget(Paragraph::new(lines), list);
    }
}

fn prompt(app: &App, spinner: char) -> Vec<Line<'_>> {
    match &app.screen {
        Screen::Listing => vec![format!("{spinner} Looking for scanners…").into()],
        Screen::PickScanner { scanners, selected } => {
            let mut lines = vec!["Select a scanner (↑/↓, Enter):".into(), Line::default()];
            lines.extend(scanners.iter().enumerate().map(|(i, scanner)| {
                let text = format!("{} ({})", scanner.title, scanner.device);
                if i == *selected {
                    Line::from(format!("> {text}")).bold()
                } else {
                    Line::from(format!("  {text}"))
                }
            }));
            lines
        }
        Screen::SaveFolder {
            scanner,
            input,
            error,
        } => {
            let mut lines = vec![
                format!("Scanner: {}", scanner.title).into(),
                Line::default(),
                "Save scans to (Enter to confirm):".into(),
                input_line(input),
            ];
            if let Some(error) = error {
                lines.push(Line::default());
                lines.push(Line::from(error.as_str()).red());
            }
            lines
        }
        Screen::PageCount { input } => {
            let mut lines: Vec<Line> = Vec::new();
            if let Some(in_use) = &app.in_use {
                lines.extend(in_use.iter().map(|l| Line::from(l.as_str())));
                lines.push(Line::default());
            }
            lines.push("How many sheets? (↑ or k/p more, ↓ or j/n fewer, Enter to confirm)".into());
            lines.push(if input.is_empty() {
                Line::from("1".dim())
            } else {
                Line::from(input.as_str()).bold()
            });
            lines
        }
        Screen::Sides { sheets, sides } => {
            let answer = match sides {
                Sides::Simplex => "No",
                Sides::Duplex => "Yes",
            };
            vec![
                format!("Sheets: {sheets}").into(),
                Line::default(),
                format!("Double-sided? {answer}  (y/n, Enter to confirm)").into(),
            ]
        }
        Screen::Waiting { sheet } => vec![
            format!("Sheet {sheet} of {}", app.sheets).into(),
            "Put it in the scanner and press Enter.".into(),
        ],
        Screen::Scanning { sheet } => {
            vec![format!("{spinner} Scanning sheet {sheet} of {}…", app.sheets).into()]
        }
        Screen::Building => vec![format!("{spinner} Building the PDF…").into()],
        Screen::Done(pdf) => {
            let mut lines: Vec<Line> = vec![
                "Done. The PDF is at:".into(),
                Line::from(pdf.display().to_string()).bold(),
            ];
            if app.no_text_layer {
                lines.push(
                    Line::from("Text recognition failed: the PDF has no text layer (see the log).")
                        .yellow(),
                );
            }
            lines.push(Line::default());
            lines.push("Press Enter to exit.".into());
            lines
        }
        Screen::Failed(reason) => {
            let mut lines: Vec<Line> = reason.lines().map(|l| Line::from(l).red()).collect();
            lines.push(Line::default());
            lines.push("Press Enter to exit.".into());
            lines
        }
    }
}

/// The text with the character under the cursor reversed.
fn input_line(input: &TextInput) -> Line<'_> {
    let (before, after) = input.split();
    let mut after = after.chars();
    let under = after.next().unwrap_or(' ').to_string();
    Line::from(vec![
        Span::raw(before),
        Span::styled(under, Style::new().reversed()),
        Span::raw(after.as_str()),
    ])
}

fn page_line(page: &Page) -> Line<'_> {
    let steps = match page.status {
        Status::Scanned => "scanned".to_owned(),
        Status::Rotated(turn) => format!("scanned → {}", turned(turn)),
        Status::Enhanced(turn) => format!("scanned → {} → enhanced", turned(turn)),
        Status::Read(turn) => format!("scanned → {} → enhanced → text read", turned(turn)),
    };
    Line::from(format!("{}  {steps}", page.name))
}

fn turned(turn: Turn) -> &'static str {
    match turn {
        Some(Rotation::None) => "rotated 0°",
        Some(Rotation::Cw90) => "rotated 90°",
        Some(Rotation::Half) => "rotated 180°",
        Some(Rotation::Cw270) => "rotated 270°",
        None => "unsure, left as is",
    }
}
