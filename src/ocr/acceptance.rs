//! TRUTH.md §15.8: on the private fixtures (§10), the text layer yields at
//! least as many of the strings of `text.txt` to `pdftotext` as the inbox-ocr
//! script's does (`script.txt`, from `scripts/make-acceptance-ref.py`). Run
//! with `--nocapture` for the strings the script finds and this does not, which
//! the user approves.

use std::{fs, path::Path, process::Command};

use opencv::core::Mat;
use unicode_normalization::UnicodeNormalization;

use super::{Engine, Model};
use crate::{fixtures, pdf, rotate};

const DPI: u32 = 300;

/// The clockwise turn of fixtures that have no expected.toml yet (ticket 24).
const TURNS: [(&str, i32); 2] = [("doc-e", 0), ("doc-f", 180)];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Printed,
    Handwritten,
}

/// What matching compares: NFKC, with no white space other than line breaks,
/// tatweel or vowel marks, and straight quotes.
fn normalized(text: &str) -> String {
    text.nfkc()
        .filter(|&c| {
            (c == '\n' || !c.is_whitespace())
                && c != '\u{640}'
                && !matches!(c, '\u{64B}'..='\u{65F}' | '\u{670}')
        })
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            c => c,
        })
        .collect()
}

/// The strings of a `text.txt`, each with its kind.
fn strings(text: &str) -> Vec<(Kind, String)> {
    let mut kind = Kind::Printed;
    let mut found = Vec::new();
    for line in text.lines() {
        match line.trim() {
            "# printed" => kind = Kind::Printed,
            "# handwritten" => kind = Kind::Handwritten,
            line if line.is_empty() || line.starts_with('#') => {}
            _ => found.push((kind, line.trim().to_owned())),
        }
    }
    found
}

/// The strings of `wanted` that `text` holds, within a line.
fn found<'a>(text: &str, wanted: &'a [(Kind, String)]) -> Vec<&'a (Kind, String)> {
    let text = normalized(text);
    wanted
        .iter()
        .filter(|(_, string)| {
            let string = normalized(string);
            text.lines().any(|line| line.contains(&string))
        })
        .collect()
}

fn pdftotext(pdf: &Path) -> Option<String> {
    let output = match Command::new("pdftotext").arg(pdf).arg("-").output() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        output => output.unwrap(),
    };
    assert!(output.status.success(), "{output:?}");
    Some(String::from_utf8(output.stdout).unwrap())
}

fn upright(folder: &Path) -> Mat {
    let page = fixtures::read(folder.join("v2_ref.png"));
    let turn = match fs::read_to_string(folder.join("expected.toml")) {
        Ok(toml) => toml
            .lines()
            .find_map(|l| l.trim().strip_prefix("rotation"))
            .and_then(|l| l.trim().strip_prefix('='))
            .map(|n| n.trim().parse().expect("a whole number of degrees"))
            .expect("a rotation in expected.toml"),
        Err(_) => {
            TURNS
                .iter()
                .find(|(name, _)| folder.file_name().is_some_and(|n| n == *name))
                .expect("a turn in TURNS")
                .1
        }
    };
    let rotation = match turn {
        0 => rotate::Rotation::None,
        90 => rotate::Rotation::Cw90,
        180 => rotate::Rotation::Half,
        270 => rotate::Rotation::Cw270,
        other => panic!("cannot turn by {other} degrees"),
    };
    rotate::apply(&page, rotation).unwrap()
}

#[test]
fn matching_ignores_what_the_fixtures_say_it_ignores() {
    let wanted = strings("# printed\nN° 12\nعبد\nL'ADRESSE\n# handwritten\nok\n# a comment\n");
    assert_eq!(wanted.len(), 4);
    assert!(wanted[3].0 == Kind::Handwritten && wanted[0].0 == Kind::Printed);
    // spaces, tatweel and vowel marks do not matter; curly quotes are straight
    let text = "N°12\nعَبــد\nL\u{2019}ADRESSE";
    assert_eq!(found(text, &wanted).len(), 3);
    // NFKC: a presentation form is its letter
    assert_eq!(found("\u{FEE2}", &[(Kind::Printed, "م".into())]).len(), 1);
    // a string is not found across two lines of the text layer
    assert!(found("N°\n12", &wanted).is_empty());
}

#[test]
fn the_text_layer_yields_as_many_strings_as_the_script() {
    let _cores = fixtures::cores();
    let folders = fixtures::holding(&["v2_ref.png", "text.txt", "script.txt"]);
    if folders.is_empty() {
        eprintln!("skipped: no fixtures");
        return;
    }
    if Command::new("pdftotext").arg("-v").output().is_err() {
        eprintln!("skipped: pdftotext is not installed");
        return;
    }
    let mut engine = Engine::new(vec![Model::French, Model::Arabic]);
    let scanned = "2026-12-11T12:00:00+01:00[+01:00]".parse().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    // [printed, handwritten] strings, found by ScanExpress and by the script
    let (mut total, mut ours, mut script) = ([0; 2], [0; 2], [0; 2]);
    let mut lost = Vec::new();
    let mut gained = 0;
    for folder in folders {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        let page = upright(&folder);
        let lines = engine.read(&page, DPI).unwrap();
        let path = scratch.path().join(format!("{name}.pdf"));
        pdf::write(&path, &[page], DPI, &scanned, Some(&[lines])).unwrap();
        if let Some(out) = std::env::var_os("SCANEXPRESS_ACCEPTANCE_OUT") {
            fs::copy(&path, Path::new(&out).join(format!("{name}.pdf"))).unwrap();
        }
        let Some(text) = pdftotext(&path) else {
            eprintln!("skipped: pdftotext is not installed");
            return;
        };
        let wanted = strings(&fs::read_to_string(folder.join("text.txt")).unwrap());
        let by_us = found(&text, &wanted);
        let by_script = found(
            &fs::read_to_string(folder.join("script.txt")).unwrap(),
            &wanted,
        );
        for (kind, _) in &wanted {
            total[(*kind == Kind::Handwritten) as usize] += 1;
        }
        for (kind, _) in &by_us {
            ours[(*kind == Kind::Handwritten) as usize] += 1;
        }
        for (kind, _) in &by_script {
            script[(*kind == Kind::Handwritten) as usize] += 1;
        }
        let missing: Vec<_> = by_script.iter().filter(|s| !by_us.contains(s)).collect();
        gained += by_us.iter().filter(|s| !by_script.contains(s)).count();
        eprintln!(
            "{name}: {} found, the script {} ({} lost)",
            by_us.len(),
            by_script.len(),
            missing.len()
        );
        lost.extend(missing.iter().map(|(_, s)| format!("{name}: {s}")));
    }
    eprintln!(
        "printed {} / {} (script {}), handwritten {} / {} (script {}); {gained} gained",
        ours[0], total[0], script[0], ours[1], total[1], script[1]
    );
    eprintln!("found by the script and not here ({}):", lost.len());
    for string in &lost {
        eprintln!("  {string}");
    }
    assert!(
        ours[0] + ours[1] >= script[0] + script[1],
        "fewer strings than the script's"
    );
}
