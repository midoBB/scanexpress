use std::{
    collections::HashMap,
    fs::{self, File},
    time::{Duration, SystemTime},
};

use anyhow::bail;
use opencv::{
    core::{self, Mat, Scalar},
    prelude::*,
};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref};

use super::*;
use crate::rotate;

const SCANNED: &str = "2026-12-11T12:00:00+01:00[+01:00]";

/// A one-colour 8-bit BGR page.
fn colour(width: i32, height: i32, bgr: [f64; 3]) -> Mat {
    Mat::new_rows_cols_with_default(
        height,
        width,
        core::CV_8UC3,
        Scalar::new(bgr[0], bgr[1], bgr[2], 0.0),
    )
    .unwrap()
}

/// An image-only PDF of ScanExpress's own, as the files "ocr" meets, and old
/// enough not to be taken for one still syncing.
fn scan(dir: &Path, name: &str, pages: usize) -> PathBuf {
    let path = dir.join(name);
    let images: Vec<Mat> = (0..pages).map(|_| colour(60, 80, [255.0; 3])).collect();
    pdf::write(&path, &images, 72, &SCANNED.parse().unwrap(), None).unwrap();
    age(&path);
    path
}

fn age(path: &Path) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
}

fn line(text: &str) -> Line {
    Line {
        text: text.into(),
        bbox: [5.0, 10.0, 55.0, 25.0],
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn text_of(bytes: &[u8], page: i32) -> String {
    Document::from_bytes(bytes, "application/pdf")
        .unwrap()
        .load_page(page)
        .unwrap()
        .to_text_page(TextPageFlags::empty())
        .unwrap()
        .to_text()
        .unwrap()
}

fn run_with(path: &Path, read: &mut Reader) -> Outcome {
    process(path, SystemTime::now(), false, read)
}

/// "ocr --redo" on "path", whose pages are all read as "text".
fn redo(path: &Path, text: &str) -> Outcome {
    age(path);
    process(path, SystemTime::now(), true, &mut |_, _| {
        Ok(vec![line(text)])
    })
}

fn skipped(reason: &str) -> Outcome {
    Outcome::Skipped(reason.into())
}

fn count(bytes: &[u8], needle: &[u8]) -> usize {
    bytes.windows(needle.len()).filter(|w| *w == needle).count()
}

#[test]
fn redo_replaces_our_own_layer_on_the_original_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = scan(dir.path(), "a.pdf", 1);
    let original = fs::read(&path).unwrap();
    let first = run_with(&path, &mut |_, _| Ok(vec![line("OLDTEXT")]));
    assert_eq!(first, Outcome::Done);

    assert_eq!(redo(&path, "NEWTEXT"), Outcome::Done);

    let after = fs::read(&path).unwrap();
    assert!(after.starts_with(&original));
    assert_eq!(count(&after, b"startxref"), 2);
    let text = text_of(&after, 0);
    assert!(
        text.contains("NEWTEXT") && !text.contains("OLDTEXT"),
        "{text}"
    );
}

/// The files of "scripts/make-redo-fixture.py": a scan, and what "inbox-ocr"
/// made of it.
const SCAN: &[u8] = include_bytes!("testdata/scan.pdf");
const INBOX_OCR: &[u8] = include_bytes!("testdata/inbox-ocr.pdf");

#[test]
fn redo_replaces_an_inbox_ocr_layer_on_the_original_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    fs::write(&path, INBOX_OCR).unwrap();
    assert!(text_of(INBOX_OCR, 0).contains("INBOXOLD"));

    assert_eq!(redo(&path, "NEWTEXT"), Outcome::Done);

    let after = fs::read(&path).unwrap();
    assert!(after.starts_with(SCAN));
    assert_eq!(count(&after, b"startxref"), 2);
    let text = text_of(&after, 0);
    assert!(
        text.contains("NEWTEXT") && !text.contains("INBOXOLD"),
        "{text}"
    );
}

#[test]
fn a_scan_gets_its_text_layer_and_keeps_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = scan(dir.path(), "a.pdf", 2);
    let before = fs::read(&path).unwrap();
    let mut seen = Vec::new();
    let finished = run_with(&path, &mut |page, dpi| {
        seen.push((page.cols(), page.rows(), dpi));
        Ok(vec![line(&format!("Facture {}", seen.len()))])
    });
    assert_eq!(finished, Outcome::Done);
    // 60x80 points at 200 dpi (MuPDF rounds the edges outwards)
    assert_eq!(seen, [(167, 223, 200); 2]);
    let after = fs::read(&path).unwrap();
    assert!(after.starts_with(&before) && after.len() > before.len());
    assert!(text_of(&after, 0).contains("Facture 1"));
    assert!(text_of(&after, 1).contains("Facture 2"));
    assert_eq!(names(dir.path()), ["a.pdf"]);
    if let Ok(out) = std::process::Command::new("pdftotext")
        .arg(&path)
        .arg("-")
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains("Facture 1") && text.contains("Facture 2"),
            "{text}"
        );
    }
}

#[test]
fn the_page_is_read_as_blue_green_red_not_red_green_blue() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("red.pdf");
    // BGR (10, 20, 200) is a red page.
    pdf::write(
        &path,
        &[colour(40, 30, [10.0, 20.0, 200.0])],
        72,
        &SCANNED.parse().unwrap(),
        None,
    )
    .unwrap();
    let bytes = fs::read(&path).unwrap();
    let update = Update::open(&bytes).unwrap();
    let image = Pages::open(&bytes)
        .unwrap()
        .render(0, 72, &update.pages()[0])
        .unwrap();
    assert_eq!((image.cols(), image.rows()), (40, 30));
    let pixel = image.at_2d::<core::Vec3b>(15, 20).unwrap();
    assert_eq!(pixel.0, [10, 20, 200]);
}

#[test]
fn nothing_found_is_done_and_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = scan(dir.path(), "blank.pdf", 1);
    let before = fs::read(&path).unwrap();
    let finished = run_with(&path, &mut |_, _| Ok(Vec::new()));
    assert_eq!(finished, Outcome::Done);
    let after = fs::read(&path).unwrap();
    assert!(after.starts_with(&before));
    // Marked, so that the next run leaves it.
    age(&path);
    let again = run_with(&path, &mut |_, _| Ok(Vec::new()));
    assert_eq!(
        again,
        Outcome::Skipped("already done by ScanExpress".into())
    );
    assert_eq!(fs::read(&path).unwrap(), after);
}

#[test]
fn every_failure_leaves_the_input_identical_and_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = scan(dir.path(), "a.pdf", 2);
    let before = fs::read(&path).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let intact = |dir: &Path| {
        assert_eq!(fs::read(dir.join("a.pdf")).unwrap(), before);
        assert_eq!(
            fs::metadata(dir.join("a.pdf")).unwrap().modified().unwrap(),
            modified
        );
        assert_eq!(names(dir), ["a.pdf"]);
    };

    // the reader fails on the second page
    let mut calls = 0;
    let finished = run_with(&path, &mut |_, _| {
        calls += 1;
        if calls == 2 {
            bail!("model broke")
        } else {
            Ok(vec![line("x")])
        }
    });
    let Outcome::Failed(error) = finished else {
        panic!("not a failure")
    };
    assert!(
        error.contains("page 2") && error.contains("model broke"),
        "{error}"
    );
    intact(dir.path());

    // the reader panics
    let finished = run_with(&path, &mut |_, _| panic!("ort crashed"));
    assert!(matches!(finished, Outcome::Failed(_)));
    intact(dir.path());
}

#[test]
fn a_file_changed_while_reading_is_left_as_its_writer_left_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = scan(dir.path(), "a.pdf", 1);
    let finished = run_with(&path, &mut |_, _| {
        // someone appends while the page is being read
        let mut file = File::options()
            .append(true)
            .open(dir.path().join("a.pdf"))
            .unwrap();
        std::io::Write::write_all(&mut file, b"\n% more").unwrap();
        Ok(vec![line("x")])
    });
    assert_eq!(finished, Outcome::Skipped(CHANGED.into()));
    assert!(fs::read(&path).unwrap().ends_with(b"\n% more"));
    assert_eq!(names(dir.path()), ["a.pdf"]);
}

#[test]
fn the_check_rejects_a_file_without_the_text_it_should_have() {
    let dir = tempfile::tempdir().unwrap();
    let path = scan(dir.path(), "a.pdf", 1);
    let original = fs::read(&path).unwrap();
    let pages = Update::open(&original).unwrap().pages().to_vec();

    let mut with_layer = Update::open(&original).unwrap();
    pdf::add_text_layer(&mut with_layer, &[vec![line("Bonjour")]], DPI).unwrap();
    let good = with_layer.finish("test", Timestamp::now()).unwrap();
    check(&original, &good, &pages, &[true]).unwrap();

    // marked, but with no layer
    let empty = Update::open(&original)
        .unwrap()
        .finish("test", Timestamp::now())
        .unwrap();
    let error = check(&original, &empty, &pages, &[true]).unwrap_err();
    assert!(format!("{error:#}").contains("no text"), "{error:#}");
    check(&original, &empty, &pages, &[false]).unwrap();

    // not the original's bytes as the prefix
    let mut other = good.clone();
    other[10] ^= 1;
    assert!(check(&original, &other, &pages, &[true]).is_err());
}

/// A one-page PDF whose page dictionary carries "extra", classic xref.
fn raw_pdf(extra: &str) -> Vec<u8> {
    raw_document("", extra, "0 g\n")
}

/// The same with "catalog" in the catalog and "content" as the page's stream.
fn raw_document(catalog: &str, extra: &str, content: &str) -> Vec<u8> {
    let objects = [
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R {extra} >>"),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    out
}

#[test]
fn a_render_has_the_size_the_text_layer_assumes() {
    // (page extras, render width x height in pixels at 72 dpi)
    let cases = [
        ("", (200, 100)),
        ("/Rotate 90", (100, 200)),
        ("/Rotate 180", (200, 100)),
        ("/Rotate 270", (100, 200)),
        ("/CropBox [20 10 120 90]", (100, 80)),
        ("/Rotate 90 /CropBox [20 10 120 90]", (80, 100)),
        ("/UserUnit 2", (400, 200)),
    ];
    for (extra, (width, height)) in cases {
        let bytes = raw_pdf(extra);
        let update = Update::open(&bytes).unwrap();
        let image = Pages::open(&bytes)
            .unwrap()
            .render(0, 72, &update.pages()[0])
            .unwrap_or_else(|e| panic!("{extra}: {e:#}"));
        assert_eq!((image.cols(), image.rows()), (width, height), "{extra}");
    }
}

#[test]
fn a_render_that_does_not_fit_the_page_boxes_is_refused() {
    let bytes = raw_pdf("");
    let update = Update::open(&bytes).unwrap();
    let mut wrong = update.pages()[0].clone();
    wrong.rotate = 90;
    let error = Pages::open(&bytes)
        .unwrap()
        .render(0, 72, &wrong)
        .unwrap_err();
    assert!(format!("{error:#}").contains("renders as"), "{error:#}");
}

#[test]
fn the_run_reports_each_file_and_whether_any_failed() {
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("notes.txt");
    fs::write(&text, "not a pdf").unwrap();
    age(&text);
    let missing = dir.path().join("missing.pdf");
    let mut out = Vec::new();
    // Neither file needs OCR, so no model is loaded.
    let failed = run(
        &[text.clone(), missing.clone()],
        vec![Model::French],
        false,
        &mut out,
    );
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.contains(&format!("{}: skipped: not a PDF", text.display())),
        "{out}"
    );
    assert!(
        out.contains(&format!("{}: skipped: cannot be read", missing.display())),
        "{out}"
    );
    assert!(
        out.ends_with("2 files: 0 done, 2 skipped, 0 failed\n"),
        "{out}"
    );
    assert!(!failed);
}

#[test]
fn the_total_of_ocr_counts_failures_without_naming_them() {
    let mut tally = Tally::default();
    let mut out = Vec::new();
    tally.report(Path::new("a.pdf"), Outcome::Failed("no".into()), &mut out);
    tally.total(Total::Ocr, &mut out);
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.ends_with("1 files: 0 done, 0 skipped, 1 failed\n"),
        "{out}"
    );
}

/// The done-when of ticket 30: a scan of ScanExpress's own, read by the
/// command, gives `pdftotext` the strings of `text.txt`; as many as the
/// layer written at scan time does.
#[test]
fn a_scan_of_our_own_yields_the_text_txt_strings_to_pdftotext() {
    use crate::{
        fixtures,
        ocr::acceptance::{found, pdftotext, strings, upright},
    };

    let _cores = fixtures::cores();
    let folders = fixtures::holding(&["v2_ref.png", "text.txt"]);
    if folders.is_empty() {
        eprintln!("skipped: no fixtures");
        return;
    }
    if std::process::Command::new("pdftotext")
        .arg("-v")
        .output()
        .is_err()
    {
        eprintln!("skipped: pdftotext is not installed");
        return;
    }
    let languages = vec![Model::French, Model::Arabic];
    let mut engine = Engine::new(languages.clone());
    let scratch = tempfile::tempdir().unwrap();
    let (mut total, mut command, mut at_scan) = (0, 0, 0);
    for folder in folders {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        let page = upright(&folder);
        let wanted = strings(&fs::read_to_string(folder.join("text.txt")).unwrap());

        // the scan flow's own output, with its layer
        let lines = engine.read(&page, 300).unwrap();
        let with_layer = scratch.path().join(format!("{name}-scan.pdf"));
        pdf::write(
            &with_layer,
            std::slice::from_ref(&page),
            300,
            &SCANNED.parse().unwrap(),
            Some(&[lines]),
        )
        .unwrap();
        let scan_time = found(&pdftotext(&with_layer).unwrap(), &wanted).len();

        // the same scan with no layer, as a file that is met later
        let plain = scratch.path().join(format!("{name}.pdf"));
        pdf::write(&plain, &[page], 300, &SCANNED.parse().unwrap(), None).unwrap();
        age(&plain);
        let before = fs::read(&plain).unwrap();
        let mut out = Vec::new();
        assert!(!run(
            std::slice::from_ref(&plain),
            languages.clone(),
            false,
            &mut out
        ));
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains(": done\n"), "{out}");
        assert!(fs::read(&plain).unwrap().starts_with(&before));
        let by_command = found(&pdftotext(&plain).unwrap(), &wanted).len();

        eprintln!(
            "{name}: {by_command} of {} found (the scan flow's layer: {scan_time})",
            wanted.len()
        );
        total += wanted.len();
        command += by_command;
        at_scan += scan_time;
    }
    eprintln!("{command} / {total} (scan flow {at_scan})");
    assert!(
        command > 0 && command * 10 >= at_scan * 9,
        "{command} against {at_scan}"
    );
}

/// "bytes" with one more update, as a viewer that sets a title would add.
fn with_later_update(bytes: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(bytes).into_owned();
    let prev = text[text.rfind("startxref").unwrap() + 9..]
        .split_whitespace()
        .next()
        .unwrap();
    let entry = |key: &str| {
        let value = &text[text.rfind(key).unwrap() + key.len()..];
        value[..value.find('R').unwrap() + 1].trim().to_owned()
    };
    let (root, info) = (entry("/Root "), entry("/Info "));
    let mut out = bytes.to_vec();
    out.push(b'\n');
    let at = out.len();
    out.extend_from_slice(b"900 0 obj\n<< /Note (later) >>\nendobj\n");
    let xref = out.len();
    out.extend_from_slice(
        format!(
            "xref\n900 1\n{at:010} 00000 n \ntrailer\n<< /Size 901 /Root {root} /Info {info} /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

/// "bytes" with the "/Info" key "from" renamed, nothing else moved.
fn renamed(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let mut out = bytes.to_vec();
    let at = out
        .windows(from.len())
        .rposition(|w| w == from.as_bytes())
        .unwrap();
    out[at..at + to.len()].copy_from_slice(to.as_bytes());
    out
}

/// What ScanExpress makes of a fresh scan.
fn done_by_us(dir: &Path) -> Vec<u8> {
    let path = scan(dir, "ours.pdf", 1);
    let done = run_with(&path, &mut |_, _| Ok(vec![line("OLDTEXT")]));
    assert_eq!(done, Outcome::Done);
    fs::read(path).unwrap()
}

/// "--redo" on a file holding "bytes" says "reason" and leaves it.
fn assert_redo_refused(bytes: &[u8], reason: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    fs::write(&path, bytes).unwrap();
    assert_eq!(redo(&path, "NEWTEXT"), skipped(reason));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(names(dir.path()), ["a.pdf"]);
}

const MISMATCH: &str = "cannot redo: the original bytes do not match the layer's record";
const CHANGED_SINCE: &str = "cannot redo: changed after its text layer was added";
const INVISIBLE: &str =
    "already has an invisible text layer (not marked by ScanExpress or inbox-ocr)";

#[test]
fn redo_refuses_our_layer_when_the_original_bytes_are_not_the_hashed_ones() {
    let dir = tempfile::tempdir().unwrap();
    let ours = done_by_us(dir.path());
    // The version in the header: still a PDF, but not the bytes that were hashed.
    let mut altered = ours.clone();
    altered[7] ^= 1;
    assert_redo_refused(&altered, MISMATCH);
    // A layer from before the marker kept a hash.
    let unhashed = renamed(&ours, "ScanExpressOCRHash", "ScanExpressOCRHasX");
    assert_redo_refused(
        &unhashed,
        "cannot redo: its layer predates the record of the original",
    );
}

#[test]
fn redo_refuses_a_file_changed_after_its_layer_was_added() {
    let dir = tempfile::tempdir().unwrap();
    let ours = done_by_us(dir.path());
    assert_redo_refused(&with_later_update(&ours), CHANGED_SINCE);
    assert_redo_refused(&with_later_update(INBOX_OCR), CHANGED_SINCE);
}

#[test]
fn redo_finds_the_original_of_an_inbox_ocr_file_without_its_base() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    let unbased = renamed(INBOX_OCR, "/InboxOCRBase", "/InboxOCRBasX");
    fs::write(&path, unbased).unwrap();
    assert_eq!(redo(&path, "NEWTEXT"), Outcome::Done);
    assert!(fs::read(&path).unwrap().starts_with(SCAN));
}

#[test]
fn an_unmarked_invisible_layer_is_skipped_with_and_without_redo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.pdf");
    let pages = [colour(60, 80, [255.0; 3])];
    let lines = [vec![line("elsewhere")]];
    pdf::write(&path, &pages, 72, &SCANNED.parse().unwrap(), Some(&lines)).unwrap();
    age(&path);
    let before = fs::read(&path).unwrap();
    let plain = run_with(&path, &mut |_, _| Ok(vec![line("x")]));
    assert_eq!(plain, skipped(INVISIBLE));
    assert_eq!(redo(&path, "x"), skipped(INVISIBLE));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn redo_reads_a_file_that_was_never_done() {
    let dir = tempfile::tempdir().unwrap();
    let path = scan(dir.path(), "a.pdf", 1);
    assert_eq!(redo(&path, "NEWTEXT"), Outcome::Done);
}

#[test]
fn a_failed_redo_keeps_the_old_layer() {
    let dir = tempfile::tempdir().unwrap();
    let ours = done_by_us(dir.path());
    let path = dir.path().join("ours.pdf");
    age(&path);
    let finished = process(&path, SystemTime::now(), true, &mut |_, _| {
        bail!("model broke")
    });
    assert!(matches!(finished, Outcome::Failed(_)));
    assert_eq!(fs::read(&path).unwrap(), ours);
    assert_eq!(names(dir.path()), ["ours.pdf"]);
}

/// One "ocrdir" pass at "now", with pages read as "x": what it printed,
/// whether anything failed, and how many pages were read.
fn pass_at(dir: &Path, options: Options, now: SystemTime) -> (String, bool, usize) {
    let mut read = 0;
    let mut out = Vec::new();
    let failed = pass(
        dir,
        options,
        now,
        &mut |_, _| {
            read += 1;
            Ok(vec![line("x")])
        },
        &mut out,
    )
    .unwrap();
    (String::from_utf8(out).unwrap(), failed, read)
}

fn pass_now(dir: &Path, options: Options) -> (String, bool, usize) {
    pass_at(dir, options, SystemTime::now())
}

fn put(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    age(&path);
    path
}

/// The files below "dir" and their bytes.
fn contents(dir: &Path) -> Vec<(String, Vec<u8>)> {
    names(dir)
        .into_iter()
        .filter(|name| dir.join(name).is_file())
        .map(|name| (name.clone(), fs::read(dir.join(name)).unwrap()))
        .collect()
}

/// The done-when folder of ticket 32.
#[test]
fn a_folder_pass_names_each_pdf_ocrs_only_the_scan_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let done = done_by_us(root);
    fs::remove_file(root.join("ours.pdf")).unwrap();
    put(root, "done.pdf", &done);
    scan(root, "plain.pdf", 1);
    put(
        root,
        "signed.pdf",
        &raw_document("/AcroForm << /SigFlags 3 /Fields [] >>", "", "0 g\n"),
    );
    put(
        root,
        "born.PDF",
        &raw_document("", "", "BT /F 12 Tf 10 10 Td (Hello) Tj ET\n"),
    );
    put(root, ".hidden.pdf", b"%PDF-1.4");
    put(root, "text.pdf", b"only text");
    // Not named as a PDF: not looked at.
    put(root, "notes.txt", b"only text");

    let (out, failed, read) = pass_now(root, Options::default());
    let at = |name: &str| root.join(name).display().to_string();
    let expected = [
        format!(
            "{}: skipped: hidden file (name starts with a dot)",
            at(".hidden.pdf")
        ),
        format!(
            "{}: skipped: already has text (not an image-only scan)",
            at("born.PDF")
        ),
        format!("{}: skipped: already done by ScanExpress", at("done.pdf")),
        format!("{}: done", at("plain.pdf")),
        format!(
            "{}: skipped: digitally signed, an update would void the signature",
            at("signed.pdf")
        ),
        format!("{}: skipped: not a PDF", at("text.pdf")),
        "6 files: 1 done, 5 skipped, 0 failed".to_owned(),
    ];
    assert_eq!(out.lines().collect::<Vec<_>>(), expected);
    assert!(!failed);
    assert_eq!(read, 1);

    // Later, so that the file just written is not taken for one still syncing.
    let before = contents(root);
    let later = SystemTime::now() + Duration::from_secs(3600);
    let (out, failed, read) = pass_at(root, Options::default(), later);
    assert!(
        out.contains("plain.pdf: skipped: already done by ScanExpress"),
        "{out}"
    );
    assert!(
        out.ends_with("6 files: 0 done, 6 skipped, 0 failed\n"),
        "{out}"
    );
    assert!(!failed);
    assert_eq!(read, 0);
    assert_eq!(contents(root), before);
}

#[test]
fn a_dry_run_says_go_or_why_not_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    scan(root, "a.pdf", 1);
    put(root, "b.pdf", b"only text");
    let before = contents(root);
    let dry = Options {
        dry_run: true,
        ..Options::default()
    };
    let (out, failed, read) = pass_now(root, dry);
    assert_eq!(
        out,
        format!(
            "{}: go\n{}: skipped: not a PDF\n2 files: 1 to do, 1 skipped\n",
            root.join("a.pdf").display(),
            root.join("b.pdf").display()
        )
    );
    assert!(!failed);
    assert_eq!(read, 0);
    assert_eq!(contents(root), before);
}

#[test]
fn a_file_that_fails_does_not_stop_the_others_and_is_named_in_the_total() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    scan(root, "a.pdf", 1);
    scan(root, "b.pdf", 1);
    let mut calls = 0;
    let mut out = Vec::new();
    let failed = pass(
        root,
        Options::default(),
        SystemTime::now(),
        &mut |_, _| {
            calls += 1;
            if calls == 1 {
                bail!("model broke")
            }
            Ok(vec![line("x")])
        },
        &mut out,
    )
    .unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(failed);
    assert!(out.contains("b.pdf: done\n"), "{out}");
    let total = format!(
        "2 files: 1 done, 0 skipped, 1 failed: {}\n",
        root.join("a.pdf").display()
    );
    assert!(out.ends_with(&total), "{out}");
}

#[test]
fn subfolders_are_read_only_when_asked_and_never_hidden_ones() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("sub/deeper")).unwrap();
    fs::create_dir(root.join(".stversions")).unwrap();
    scan(root, "sub/deeper/a.pdf", 1);
    scan(root, ".stversions/old.pdf", 1);
    scan(root, "z.pdf", 1);

    let dry = Options {
        dry_run: true,
        ..Options::default()
    };
    let (out, _, _) = pass_now(root, dry);
    assert!(out.ends_with("1 files: 1 to do, 0 skipped\n"), "{out}");
    let (out, _, _) = pass_now(
        root,
        Options {
            recursive: true,
            ..dry
        },
    );
    assert!(out.contains("sub/deeper/a.pdf: go"), "{out}");
    assert!(!out.contains("old.pdf"), "{out}");
    assert!(out.ends_with("2 files: 2 to do, 0 skipped\n"), "{out}");
}

#[test]
fn a_linked_pdf_is_skipped_and_a_linked_folder_is_not_entered() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = scan(outside.path(), "far.pdf", 1);
    let before = fs::read(&file).unwrap();
    std::os::unix::fs::symlink(&file, root.join("link.pdf")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join("away")).unwrap();

    let recursive = Options {
        recursive: true,
        ..Options::default()
    };
    let (out, failed, read) = pass_now(root, recursive);
    assert!(
        out.contains("link.pdf: skipped: a symbolic link\n"),
        "{out}"
    );
    assert!(
        out.ends_with("1 files: 0 done, 1 skipped, 0 failed\n"),
        "{out}"
    );
    assert!(!failed);
    assert_eq!(read, 0);
    assert_eq!(fs::read(&file).unwrap(), before);
}

/// How a page of the acceptance test stores what it shows.
struct Variant {
    name: &'static str,
    /// The page's /Rotate; the image is stored turned back by as much.
    rotate: i32,
    /// Whether the sheet is a part of a larger page, cut out by /CropBox.
    cropped: bool,
}

const VARIANTS: [Variant; 6] = [
    variant("plain", 0, false),
    variant("rot90", 90, false),
    variant("rot180", 180, false),
    variant("rot270", 270, false),
    variant("cropped", 0, true),
    variant("rot90-cropped", 90, true),
];

const fn variant(name: &'static str, rotate: i32, cropped: bool) -> Variant {
    Variant {
        name,
        rotate,
        cropped,
    }
}

/// A one-page image-only PDF that shows "page", scanned at 300 dpi, as
/// "variant" stores it.
fn image_only(page: &Mat, variant: &Variant) -> Vec<u8> {
    let back = match variant.rotate {
        0 => rotate::Rotation::None,
        90 => rotate::Rotation::Cw270,
        180 => rotate::Rotation::Half,
        270 => rotate::Rotation::Cw90,
        other => panic!("cannot turn by {other} degrees"),
    };
    let stored = rotate::apply(page, back).unwrap();
    let data = pdf::deflated_rgb(&stored).unwrap();

    let points = |pixels: i32| pixels as f32 * 72.0 / 300.0;
    let (width, height) = (points(stored.cols()), points(stored.rows()));
    // Unequal margins, so that a shift along the wrong side shows.
    let [left, bottom, right, top] = if variant.cropped {
        [36.0, 54.0, 18.0, 72.0]
    } else {
        [0.0; 4]
    };

    let [catalog, tree, leaf, image, content] = [1, 2, 3, 4, 5].map(Ref::new);
    let mut pdf = Pdf::new();
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree).kids([leaf]).count(1);
    let mut xobject = pdf.image_xobject(image, &data);
    xobject.filter(Filter::FlateDecode);
    xobject
        .width(stored.cols())
        .height(stored.rows())
        .bits_per_component(8);
    xobject.color_space().device_rgb();
    xobject.finish();
    let mut draw = Content::new();
    draw.transform([width, 0.0, 0.0, height, left, bottom]);
    draw.x_object(Name(b"Scan"));
    pdf.stream(content, &draw.finish());
    let mut sheet = pdf.page(leaf);
    sheet
        .parent(tree)
        .media_box(Rect::new(
            0.0,
            0.0,
            left + width + right,
            bottom + height + top,
        ))
        .rotate(variant.rotate)
        .contents(content);
    if variant.cropped {
        sheet.crop_box(Rect::new(left, bottom, left + width, bottom + height));
    }
    sheet.resources().x_objects().pair(Name(b"Scan"), image);
    sheet.finish();
    pdf.finish()
}

/// The middle of each word that "pdftotext" finds once on the page at "path",
/// in points of the page as shown.
fn placed(path: &Path) -> HashMap<String, (f32, f32)> {
    let output = std::process::Command::new("pdftotext")
        .args(["-cropbox", "-bbox"])
        .arg(path)
        .arg("-")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let mut words = HashMap::new();
    for line in String::from_utf8(output.stdout).unwrap().lines() {
        let Some(word) = line.trim().strip_prefix("<word ") else {
            continue;
        };
        // xMin, yMin, xMax and yMax, then the word itself
        let quoted: Vec<f32> = word
            .split('"')
            .skip(1)
            .step_by(2)
            .map(|n| n.parse().unwrap())
            .collect();
        let text = word[word.find('>').unwrap() + 1..].trim_end_matches("</word>");
        let middle = ((quoted[0] + quoted[2]) / 2.0, (quoted[1] + quoted[3]) / 2.0);
        words
            .entry(text.to_owned())
            .and_modify(|at| *at = None)
            .or_insert(Some(middle));
    }
    words
        .into_iter()
        .filter_map(|(word, at)| Some((word, at?)))
        .collect()
}

/// TRUTH.md §15.8 for the command (ticket 33): the fixtures as image-only
/// PDFs, also turned by /Rotate and cut out by /CropBox, give `pdftotext` at
/// least as many strings of `text.txt` as the inbox-ocr script's output of the
/// same pages (`script.txt`). Run with `--nocapture` for the strings the
/// script finds and this does not, which the user approves. The words must also
/// lie where they do on the plain page.
#[test]
fn an_image_only_pdf_yields_as_many_strings_as_the_script() {
    use crate::{
        fixtures,
        ocr::acceptance::{found, pdftotext, strings, upright},
    };

    let _cores = fixtures::cores();
    let folders = fixtures::holding(&["v2_ref.png", "text.txt", "script.txt"]);
    if folders.is_empty() {
        eprintln!("skipped: no fixtures");
        return;
    }
    if std::process::Command::new("pdftotext")
        .arg("-v")
        .output()
        .is_err()
    {
        eprintln!("skipped: pdftotext is not installed");
        return;
    }

    let scratch = tempfile::tempdir().unwrap();
    let mut pages = Vec::new();
    let mut files = Vec::new();
    for folder in &folders {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        let page = upright(folder);
        for variant in &VARIANTS {
            let path = scratch
                .path()
                .join(format!("{name}-{}-ocr.pdf", variant.name));
            fs::write(&path, image_only(&page, variant)).unwrap();
            age(&path);
            files.push(path);
        }
        pages.push((name, folder));
    }
    let mut out = Vec::new();
    assert!(!run(
        &files,
        vec![Model::French, Model::Arabic],
        false,
        &mut out
    ));
    let out = String::from_utf8(out).unwrap();
    assert_eq!(out.matches(": done\n").count(), files.len(), "{out}");
    if let Some(keep) = std::env::var_os("SCANEXPRESS_ACCEPTANCE_OUT") {
        for file in &files {
            fs::copy(file, Path::new(&keep).join(file.file_name().unwrap())).unwrap();
        }
    }

    // per variant: strings found by the command, and by the script
    let mut totals = [(0, 0); VARIANTS.len()];
    for ((name, folder), files) in pages.iter().zip(files.chunks(VARIANTS.len())) {
        let wanted = strings(&fs::read_to_string(folder.join("text.txt")).unwrap());
        let script = fs::read_to_string(folder.join("script.txt")).unwrap();
        let by_script = found(&script, &wanted);
        // the first variant is the plain page, which the others are held to
        let plain = found(&pdftotext(&files[0]).unwrap(), &wanted);
        let plain_words = placed(&files[0]);
        for ((variant, file), total) in VARIANTS.iter().zip(files).zip(&mut totals) {
            let text = pdftotext(file).unwrap();
            let by_us = found(&text, &wanted);
            let lost: Vec<_> = by_script.iter().filter(|s| !by_us.contains(s)).collect();
            eprintln!(
                "{name} {}: {} of {} found, the script {} ({} lost)",
                variant.name,
                by_us.len(),
                wanted.len(),
                by_script.len(),
                lost.len()
            );
            total.0 += by_us.len();
            total.1 += by_script.len();
            for (_, string) in &lost {
                eprintln!("  lost: {string}");
            }
            for (_, string) in plain.iter().filter(|s| !by_us.contains(s)) {
                eprintln!("  not found, unlike in plain: {string}");
            }
            for (_, string) in by_us.iter().filter(|s| !plain.contains(s)) {
                eprintln!("  found, unlike in plain: {string}");
            }

            let words = placed(file);
            let mut off: Vec<f32> = plain_words
                .iter()
                .filter_map(|(word, (x, y))| {
                    let (a, b) = words.get(word)?;
                    Some((x - a).abs().max((y - b).abs()))
                })
                .collect();
            off.sort_by(f32::total_cmp);
            // nineteen in twenty: a word read differently may match another
            assert!(
                !off.is_empty() && off[off.len() * 19 / 20] < 3.0,
                "{name} {}: the text is not where it is on the plain page",
                variant.name
            );
        }
    }
    for (variant, (ours, script)) in VARIANTS.iter().zip(totals) {
        eprintln!("{}: {ours} found, the script {script}", variant.name);
    }
    for (variant, (ours, script)) in VARIANTS.iter().zip(totals) {
        assert!(
            ours >= script,
            "{}: fewer strings than the script's",
            variant.name
        );
    }
}
