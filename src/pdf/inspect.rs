//! Which PDFs to leave alone (TRUTH.md §16.1, ticket 29).
//!
//! "inspect" reads a file and says "go" or names the reason to skip it. It
//! runs no OCR and writes nothing. Reasons are fixed sentences: nothing from
//! the document (text, metadata, field names) ever reaches a message.

use std::{
    collections::HashSet,
    fmt, fs,
    path::Path,
    time::{Duration, SystemTime},
};

use mupdf::pdf::PdfObject;

use super::update::{
    self, BASE, INBOX, INBOX_BASE, MARKER, Unfit, Unstrippable, deref, info_entry,
};

/// A file modified more recently than this may still be syncing.
const SETTLE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Go,
    Skip(Reason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Name starts with a dot. This also keeps "ocrdir" off the hidden
    /// temporary files its own commit writes (§16.2).
    Hidden,
    /// Modified in the last 30 s, or in the future.
    Syncing,
    Unreadable,
    NotPdf,
    Damaged,
    Encrypted,
    Signed,
    DoneByScanExpress,
    DoneByInboxOcr,
    RealText,
    InvisibleText,
    RedoMismatch,
    RedoNoHash,
    RedoChangedSince,
    RedoNoOriginal,
}

impl From<Unstrippable> for Reason {
    fn from(why: Unstrippable) -> Self {
        match why {
            Unstrippable::Mismatch => Self::RedoMismatch,
            Unstrippable::NoHash => Self::RedoNoHash,
            Unstrippable::ChangedSince => Self::RedoChangedSince,
            Unstrippable::NoOriginal => Self::RedoNoOriginal,
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Hidden => "hidden file (name starts with a dot)",
            Self::Syncing => "modified in the last 30 seconds, may still be syncing",
            Self::Unreadable => "cannot be read",
            Self::NotPdf => "not a PDF",
            Self::Damaged => "damaged PDF",
            Self::Encrypted => "encrypted",
            Self::Signed => "digitally signed, an update would void the signature",
            Self::DoneByScanExpress => "already done by ScanExpress",
            Self::DoneByInboxOcr => "already done by inbox-ocr",
            Self::RealText => "already has text (not an image-only scan)",
            Self::InvisibleText => {
                "already has an invisible text layer (not marked by ScanExpress or inbox-ocr)"
            }
            Self::RedoMismatch => "cannot redo: the original bytes do not match the layer's record",
            Self::RedoNoHash => "cannot redo: its layer predates the record of the original",
            Self::RedoChangedSince => "cannot redo: changed after its text layer was added",
            Self::RedoNoOriginal => "cannot redo: the original cannot be recovered",
        })
    }
}

/// Decides about the file at "path". "now" is the clock the 30 s rule uses;
/// "redo" ignores the two "already done" markers: the layer must then come
/// off ([`update::strip`]), and the text gates apply to the original under it.
pub fn inspect(path: &Path, now: SystemTime, redo: bool) -> Verdict {
    match decide(path, now, redo) {
        Ok(()) => Verdict::Go,
        Err(reason) => Verdict::Skip(reason),
    }
}

fn decide(path: &Path, now: SystemTime, redo: bool) -> Result<(), Reason> {
    if path
        .file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
    {
        return Err(Reason::Hidden);
    }
    let meta = fs::metadata(path).map_err(|_| Reason::Unreadable)?;
    if !meta.is_file() {
        return Err(Reason::Unreadable);
    }
    let modified = meta.modified().map_err(|_| Reason::Unreadable)?;
    if now
        .duration_since(modified)
        .map_or(true, |age| age < SETTLE)
    {
        return Err(Reason::Syncing);
    }
    let bytes = fs::read(path).map_err(|_| Reason::Unreadable)?;

    let parsed = update::read(&bytes).map_err(|unfit| match unfit {
        Unfit::NotPdf => Reason::NotPdf,
        Unfit::Encrypted => Reason::Encrypted,
        Unfit::Damaged(_) => Reason::Damaged,
    })?;

    if !redo {
        let has = |key| -> Result<bool, Reason> {
            info_entry(&parsed.doc, key)
                .map(|entry| entry.is_some())
                .map_err(|_| Reason::Damaged)
        };
        if has(MARKER)? || has(BASE)? {
            return Err(Reason::DoneByScanExpress);
        }
        if has(INBOX)? || has(INBOX_BASE)? {
            return Err(Reason::DoneByInboxOcr);
        }
    }
    if is_signed(&parsed.doc).map_err(|_| Reason::Damaged)? {
        return Err(Reason::Signed);
    }
    let original = if redo {
        let kept = update::strip(&bytes)?;
        update::read(kept).map_err(|_| Reason::Damaged)?
    } else {
        parsed
    };
    let mut invisible = false;
    for page in original.page_dicts() {
        match page_text(page).map_err(|_| Reason::Damaged)? {
            Text::Real => return Err(Reason::RealText),
            Text::Invisible => invisible = true,
            Text::None => {}
        }
    }
    if invisible {
        return Err(Reason::InvisibleText);
    }
    Ok(())
}

/// A signature on the file, or a place for one: "/SigFlags", a signature
/// field anywhere in "/AcroForm", or a "/DocMDP" permission. An update after
/// a signature voids it, so an unsigned signature field is skipped too.
fn is_signed(doc: &mupdf::pdf::PdfDocument) -> anyhow::Result<bool> {
    let root = doc.trailer()?.get_dict("Root")?;
    let Some(root) = root.map(|r| deref(&r)).transpose()?.flatten() else {
        return Ok(false);
    };
    if let Some(perms) = root
        .get_dict("Perms")?
        .map(|p| deref(&p))
        .transpose()?
        .flatten()
        && perms.is_dict()?
        && perms.get_dict("DocMDP")?.is_some()
    {
        return Ok(true);
    }
    let Some(form) = root
        .get_dict("AcroForm")?
        .map(|f| deref(&f))
        .transpose()?
        .flatten()
        .filter(|f| f.is_dict().unwrap_or(false))
    else {
        return Ok(false);
    };
    if let Some(flags) = form
        .get_dict("SigFlags")?
        .map(|f| deref(&f))
        .transpose()?
        .flatten()
        && flags.is_number()?
        && flags.as_int()? & 3 != 0
    {
        return Ok(true);
    }
    let fields = form
        .get_dict("Fields")?
        .map(|f| deref(&f))
        .transpose()?
        .flatten();
    let mut seen = HashSet::new();
    let mut budget = MAX_FIELDS;
    for field in array_items(fields.as_ref())? {
        if field_is_signature(&field, false, 0, &mut seen, &mut budget)? {
            return Ok(true);
        }
    }
    Ok(false)
}

const MAX_FIELDS: usize = 100_000;
const MAX_FIELD_DEPTH: usize = 32;

fn array_items(array: Option<&PdfObject>) -> anyhow::Result<Vec<PdfObject>> {
    let Some(array) = array.filter(|a| a.is_array().unwrap_or(false)) else {
        return Ok(Vec::new());
    };
    let mut items = Vec::new();
    for i in 0..array.len()? {
        items.extend(array.get_array(i as i32)?);
    }
    Ok(items)
}

/// "/FT" is inherited from the parent field, so it is passed down.
fn field_is_signature(
    field: &PdfObject,
    inherited: bool,
    depth: usize,
    seen: &mut HashSet<i32>,
    budget: &mut usize,
) -> anyhow::Result<bool> {
    *budget = budget.saturating_sub(1);
    if *budget == 0 || depth > MAX_FIELD_DEPTH {
        // Too much to read to be sure: not a PDF to write into.
        anyhow::bail!("the form is too large to read");
    }
    if field.is_indirect()? && !seen.insert(field.as_indirect()?) {
        return Ok(false);
    }
    let Some(dict) = deref(field)?.filter(|d| d.is_dict().unwrap_or(false)) else {
        return Ok(false);
    };
    let own = dict
        .get_dict("FT")?
        .map(|t| deref(&t))
        .transpose()?
        .flatten();
    let signature = match own {
        Some(kind) if kind.is_name()? => kind.as_name()? == b"Sig",
        _ => inherited,
    };
    let kids = dict
        .get_dict("Kids")?
        .map(|k| deref(&k))
        .transpose()?
        .flatten();
    let kids = array_items(kids.as_ref())?;
    if kids.is_empty() {
        return Ok(signature);
    }
    for kid in kids {
        if field_is_signature(&kid, signature, depth + 1, seen, budget)? {
            return Ok(true);
        }
    }
    Ok(false)
}

enum Text {
    None,
    /// Only in render mode 3: an OCR layer.
    Invisible,
    Real,
}

/// The text drawn on the page, or in a form it draws. The render mode starts
/// at 0 on every page.
fn page_text(page: &PdfObject) -> anyhow::Result<Text> {
    // Streams are read through their reference: MuPDF loads a stream by
    // object number, not from the resolved dictionary.
    let contents = page.get_dict("Contents")?;
    let mut data = Vec::new();
    match contents.as_ref().map(deref).transpose()?.flatten() {
        Some(array) if array.is_array()? => {
            for part in array_items(Some(&array))? {
                if part.is_stream()? {
                    data.extend(part.read_stream()?);
                    data.push(b'\n');
                }
            }
        }
        Some(_) => {
            if let Some(stream) = contents.filter(|c| c.is_stream().unwrap_or(false)) {
                data = stream.read_stream()?;
            }
        }
        None => {}
    }
    let resources = page
        .get_dict_inheritable("Resources")?
        .map(|r| deref(&r))
        .transpose()?
        .flatten();
    let mut scan = Scan {
        done: HashSet::new(),
        invisible: false,
    };
    Ok(if scan.run(&data, resources.as_ref(), 0, 0)? {
        Text::Real
    } else if scan.invisible {
        Text::Invisible
    } else {
        Text::None
    })
}

const MAX_DEPTH: usize = 16;

struct Scan {
    /// (form object, mode it was entered in) already scanned without a hit:
    /// scanning it again would give the same answer, and a form that draws
    /// itself, or many times, then costs nothing.
    done: HashSet<(i32, i32)>,
    /// Text was shown in mode 3.
    invisible: bool,
}

impl Scan {
    /// "true" at the first text shown in a mode other than 3; text shown in
    /// mode 3 before that sets "invisible".
    fn run(
        &mut self,
        data: &[u8],
        resources: Option<&PdfObject>,
        start_mode: i32,
        depth: usize,
    ) -> anyhow::Result<bool> {
        let mut mode = start_mode;
        let mut saved: Vec<i32> = Vec::new();
        let mut number = 0.0_f64;
        let mut name: Vec<u8> = Vec::new();
        let mut text = false;
        let mut lexer = Lexer { data, at: 0 };
        while let Some(token) = lexer.next() {
            match token {
                Token::Number(n) => number = n,
                Token::Name(n) => name = n,
                Token::Text(nonempty) => text |= nonempty,
                Token::Operator(op) => {
                    match op {
                        b"q" => saved.push(mode),
                        b"Q" => mode = saved.pop().unwrap_or(mode),
                        b"Tr" => mode = number as i32,
                        b"Tj" | b"TJ" | b"'" | b"\"" if text && mode != 3 => return Ok(true),
                        b"Tj" | b"TJ" | b"'" | b"\"" => self.invisible |= text,
                        b"Do" => {
                            if self.scan_form(resources, &name, mode, depth)? {
                                return Ok(true);
                            }
                        }
                        b"BI" => lexer.skip_inline_image(),
                        _ => {}
                    }
                    text = false;
                    name.clear();
                }
            }
        }
        Ok(false)
    }

    fn scan_form(
        &mut self,
        resources: Option<&PdfObject>,
        name: &[u8],
        mode: i32,
        depth: usize,
    ) -> anyhow::Result<bool> {
        let (Some(resources), Ok(name)) = (resources, std::str::from_utf8(name)) else {
            return Ok(false);
        };
        let Some(xobjects) = resources
            .get_dict("XObject")?
            .map(|x| deref(&x))
            .transpose()?
            .flatten()
            .filter(|x| x.is_dict().unwrap_or(false))
        else {
            return Ok(false);
        };
        let Some(entry) = xobjects.get_dict(name)? else {
            return Ok(false);
        };
        if !entry.is_stream()? {
            return Ok(false);
        }
        let Some(form) = deref(&entry)? else {
            return Ok(false);
        };
        let is_form = form
            .get_dict("Subtype")?
            .map(|s| deref(&s))
            .transpose()?
            .flatten()
            .is_some_and(|s| {
                s.is_name().unwrap_or(false) && s.as_name().is_ok_and(|n| n == b"Form")
            });
        if !is_form || depth >= MAX_DEPTH {
            return Ok(false);
        }
        if entry.is_indirect()? && !self.done.insert((entry.as_indirect()?, mode)) {
            return Ok(false);
        }
        let own = form
            .get_dict("Resources")?
            .map(|r| deref(&r))
            .transpose()?
            .flatten();
        let data = entry.read_stream()?;
        self.run(&data, own.as_ref().or(Some(resources)), mode, depth + 1)
    }
}

enum Token<'a> {
    Number(f64),
    Name(Vec<u8>),
    /// A string; whether it has any content.
    Text(bool),
    Operator(&'a [u8]),
}

/// Just enough of a content stream's syntax to find operators: strings,
/// hex strings, names, comments and inline images are told from operators.
struct Lexer<'a> {
    data: &'a [u8],
    at: usize,
}

fn is_space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_delimiter(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

impl<'a> Lexer<'a> {
    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            let b = *self.data.get(self.at)?;
            match b {
                _ if is_space(b) => self.at += 1,
                b'%' => {
                    while self
                        .data
                        .get(self.at)
                        .is_some_and(|b| !matches!(b, 10 | 13))
                    {
                        self.at += 1;
                    }
                }
                b'(' => return Some(self.string()),
                b'<' if self.data.get(self.at + 1) == Some(&b'<') => self.at += 2,
                b'<' => return Some(self.hex()),
                b'>' | b'[' | b']' | b'{' | b'}' | b')' => self.at += 1,
                b'/' => return Some(self.name()),
                _ => {
                    let start = self.at;
                    while self
                        .data
                        .get(self.at)
                        .is_some_and(|b| !is_space(*b) && !is_delimiter(*b))
                    {
                        self.at += 1;
                    }
                    let word = &self.data[start..self.at];
                    return Some(
                        match std::str::from_utf8(word).ok().and_then(|w| w.parse().ok()) {
                            Some(n) => Token::Number(n),
                            None => Token::Operator(word),
                        },
                    );
                }
            }
        }
    }

    fn string(&mut self) -> Token<'a> {
        self.at += 1;
        let (mut depth, mut nonempty) = (1, false);
        while let Some(&b) = self.data.get(self.at) {
            self.at += 1;
            match b {
                b'\\' => {
                    self.at += 1;
                    nonempty = true;
                }
                b'(' => {
                    depth += 1;
                    nonempty = true;
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    nonempty = true;
                }
                _ => nonempty = true,
            }
        }
        Token::Text(nonempty)
    }

    fn hex(&mut self) -> Token<'a> {
        self.at += 1;
        let mut nonempty = false;
        while let Some(&b) = self.data.get(self.at) {
            self.at += 1;
            if b == b'>' {
                break;
            }
            nonempty |= !is_space(b);
        }
        Token::Text(nonempty)
    }

    fn name(&mut self) -> Token<'a> {
        self.at += 1;
        let mut name = Vec::new();
        while let Some(&b) = self.data.get(self.at) {
            if is_space(b) || is_delimiter(b) {
                break;
            }
            self.at += 1;
            let hex = |i: usize| self.data.get(i).and_then(|d| (*d as char).to_digit(16));
            if b == b'#'
                && let (Some(hi), Some(lo)) = (hex(self.at), hex(self.at + 1))
            {
                name.push((hi * 16 + lo) as u8);
                self.at += 2;
            } else {
                name.push(b);
            }
        }
        Token::Name(name)
    }

    /// After "BI": the key/value pairs up to "ID", then the data up to "EI".
    fn skip_inline_image(&mut self) {
        while let Some(token) = self.next() {
            if matches!(token, Token::Operator(b"ID")) {
                break;
            }
        }
        // One whitespace byte follows "ID"; then binary data, which ends at
        // an "EI" standing alone.
        self.at += 1;
        let data = self.data;
        let mut i = self.at;
        while i + 1 < data.len() {
            if &data[i..i + 2] == b"EI"
                && (i == self.at || is_space(data[i - 1]))
                && data
                    .get(i + 2)
                    .is_none_or(|b| is_space(*b) || is_delimiter(*b))
            {
                self.at = i + 2;
                return;
            }
            i += 1;
        }
        self.at = data.len();
    }
}

#[cfg(test)]
mod tests {
    use std::{process::Command, time::Duration};

    use jiff::Timestamp;
    use pdf_writer::{Finish, Name, Pdf, Rect, Ref, TextStr};

    use super::*;
    use crate::pdf::update::{Overlay, Update};

    /// One page holding a 1x1 image: what a plain scan looks like.
    /// "info" entries go in /Info.
    fn scan(info: &[&str]) -> Vec<u8> {
        let (catalog, tree, page, image, content, doc_info) = (
            Ref::new(1),
            Ref::new(2),
            Ref::new(3),
            Ref::new(4),
            Ref::new(5),
            Ref::new(6),
        );
        let mut pdf = Pdf::new();
        pdf.catalog(catalog).pages(tree);
        pdf.pages(tree).kids([page]).count(1);
        {
            let mut page = pdf.page(page);
            page.parent(tree)
                .media_box(Rect::new(0.0, 0.0, 100.0, 100.0))
                .contents(content);
            page.resources().x_objects().pair(Name(b"Im"), image);
        }
        let mut xobject = pdf.image_xobject(image, &[0, 0, 0]);
        xobject.width(1).height(1).bits_per_component(8);
        xobject.color_space().device_rgb();
        xobject.finish();
        pdf.stream(content, b"q 100 0 0 100 0 0 cm /Im Do Q\n");
        if !info.is_empty() {
            let mut dict = pdf.document_info(doc_info);
            for key in info {
                dict.pair(Name(key.as_bytes()), TextStr("x"));
            }
        }
        pdf.finish()
    }

    /// A file old enough to be settled, and the "now" to judge it by.
    fn on_disk(name: &str, bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf, SystemTime) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        (dir, path, modified + Duration::from_secs(3600))
    }

    fn verdict(name: &str, bytes: &[u8]) -> Verdict {
        let (_dir, path, now) = on_disk(name, bytes);
        inspect(&path, now, false)
    }

    fn skip(reason: Reason) -> Verdict {
        Verdict::Skip(reason)
    }

    #[test]
    fn a_plain_scan_goes() {
        assert_eq!(verdict("a.pdf", &scan(&[])), Verdict::Go);
    }

    #[test]
    fn dotfiles_are_skipped() {
        assert_eq!(verdict(".a.pdf", &scan(&[])), skip(Reason::Hidden));
    }

    #[test]
    fn a_file_modified_in_the_last_30_s_is_skipped() {
        let (_dir, path, modified) = on_disk("a.pdf", &scan(&[]));
        let modified = modified - Duration::from_secs(3600);
        let at = |secs| modified + Duration::from_secs(secs);
        assert_eq!(inspect(&path, at(29), false), skip(Reason::Syncing));
        assert_eq!(inspect(&path, at(30), false), Verdict::Go);
        // A clock behind the file's own mtime: still being written.
        assert_eq!(
            inspect(&path, modified - Duration::from_secs(5), false),
            skip(Reason::Syncing)
        );
    }

    #[test]
    fn what_is_not_a_readable_pdf_is_named() {
        assert_eq!(verdict("a.pdf", b"just some text\n"), skip(Reason::NotPdf));
        assert_eq!(verdict("a.pdf", b""), skip(Reason::NotPdf));
        let good = scan(&[]);
        // Cut off before the cross-reference table.
        assert_eq!(
            verdict("a.pdf", &good[..good.len() / 2]),
            skip(Reason::Damaged)
        );
        let (dir, _, now) = on_disk("a.pdf", &good);
        assert_eq!(
            inspect(&dir.path().join("missing.pdf"), now, false),
            skip(Reason::Unreadable)
        );
        let sub = dir.path().join("folder.pdf");
        fs::create_dir(&sub).unwrap();
        assert_eq!(inspect(&sub, now, false), skip(Reason::Unreadable));
    }

    #[test]
    fn encrypted_files_are_skipped_even_with_an_empty_user_password() {
        let dir = tempfile::tempdir().unwrap();
        let (plain, locked) = (dir.path().join("p.pdf"), dir.path().join("e.pdf"));
        fs::write(&plain, scan(&[])).unwrap();
        for user in ["", "secret"] {
            let status = Command::new("qpdf")
                .args(["--encrypt", user, "owner", "256", "--"])
                .arg(&plain)
                .arg(&locked)
                .status()
                .expect("qpdf");
            assert!(status.success());
            let bytes = fs::read(&locked).unwrap();
            assert_eq!(
                verdict("e.pdf", &bytes),
                skip(Reason::Encrypted),
                "{user:?}"
            );
        }
    }

    /// A real ScanExpress output, and an "inbox-ocr"-style marker.
    #[test]
    fn files_already_done_are_named_and_redo_overrides_only_those() {
        let original = scan(&[]);
        let mut update = Update::open(&original).unwrap();
        let font = update.alloc();
        update
            .add(font, |chunk| {
                chunk.type1_font(font).base_font(Name(b"Helvetica"));
            })
            .unwrap();
        update
            .overlay(
                0,
                Overlay {
                    before: b"q\n".to_vec(),
                    after: b"Q\nq\nBT 3 Tr /OCRF 12 Tf 20 50 Td (HIDDEN) Tj ET\nQ\n".to_vec(),
                    fonts: vec![("OCRF".to_string(), font)],
                },
            )
            .unwrap();
        let at: Timestamp = "2026-12-11T12:00:00Z".parse().unwrap();
        let ours = update.finish("0.1.0", at).unwrap();
        let inbox = include_bytes!("../standalone/testdata/inbox-ocr.pdf").to_vec();

        assert_eq!(verdict("a.pdf", &ours), skip(Reason::DoneByScanExpress));
        assert_eq!(verdict("a.pdf", &inbox), skip(Reason::DoneByInboxOcr));
        for bytes in [&ours, &inbox] {
            let (_dir, path, now) = on_disk("a.pdf", bytes);
            assert_eq!(inspect(&path, now, true), Verdict::Go);
        }
    }

    #[derive(Clone, Copy)]
    enum Acro {
        None,
        /// "/SigFlags 3", no fields.
        Flags,
        /// A text field and nothing else: a plain form.
        TextField,
        /// A signature field (empty, or signed when "/V" is there).
        SigField,
        /// The "/FT /Sig" sits on the parent of the field in "/Fields".
        InheritedSigField,
        /// "/Perms /DocMDP" in the catalog.
        DocMdp,
    }

    /// A document of the given pages. A page is a list of content streams.
    /// "form" is the content of a form XObject "/Fm" every page can draw.
    fn doc(pages: &[&[&str]], form: Option<&str>, acro: Acro) -> Vec<u8> {
        let (catalog, tree, image, fm, font) = (
            Ref::new(1),
            Ref::new(2),
            Ref::new(3),
            Ref::new(4),
            Ref::new(5),
        );
        let (field, kid, sig) = (Ref::new(6), Ref::new(7), Ref::new(8));
        let mut next = 20;
        let mut ids = || {
            next += 1;
            Ref::new(next)
        };
        let page_ids: Vec<Ref> = pages.iter().map(|_| ids()).collect();
        let mut pdf = Pdf::new();
        {
            let mut cat = pdf.catalog(catalog);
            cat.pages(tree);
            match acro {
                Acro::None => {}
                Acro::Flags => {
                    cat.insert(Name(b"AcroForm"))
                        .dict()
                        .pair(Name(b"SigFlags"), 3);
                }
                Acro::TextField | Acro::SigField | Acro::InheritedSigField => {
                    cat.insert(Name(b"AcroForm"))
                        .dict()
                        .insert(Name(b"Fields"))
                        .array()
                        .item(field);
                }
                Acro::DocMdp => {
                    cat.insert(Name(b"Perms"))
                        .dict()
                        .insert(Name(b"DocMDP"))
                        .primitive(sig);
                }
            }
        }
        pdf.pages(tree)
            .kids(page_ids.clone())
            .count(pages.len() as i32);
        pdf.type1_font(font).base_font(Name(b"Helvetica"));
        let mut xobject = pdf.image_xobject(image, &[0, 0, 0]);
        xobject.width(1).height(1).bits_per_component(8);
        xobject.color_space().device_rgb();
        xobject.finish();
        let mut form_dict = pdf.form_xobject(fm, form.unwrap_or("").as_bytes());
        form_dict.bbox(Rect::new(0.0, 0.0, 100.0, 100.0));
        {
            let mut res = form_dict.resources();
            res.fonts().pair(Name(b"F1"), font);
            res.x_objects().pair(Name(b"Fm"), fm);
        }
        form_dict.finish();
        match acro {
            Acro::TextField => {
                pdf.indirect(field)
                    .dict()
                    .pair(Name(b"FT"), Name(b"Tx"))
                    .pair(Name(b"T"), TextStr("name"));
            }
            Acro::SigField => {
                pdf.indirect(field)
                    .dict()
                    .pair(Name(b"FT"), Name(b"Sig"))
                    .pair(Name(b"T"), TextStr("sig"));
            }
            Acro::InheritedSigField => {
                let mut parent = pdf.indirect(field).dict();
                parent.pair(Name(b"FT"), Name(b"Sig"));
                parent.insert(Name(b"Kids")).array().item(kid);
                parent.finish();
                pdf.indirect(kid).dict().pair(Name(b"T"), TextStr("sig"));
            }
            Acro::DocMdp => {
                pdf.indirect(sig).dict().pair(Name(b"Type"), Name(b"Sig"));
            }
            _ => {}
        }
        for (page_id, streams) in page_ids.iter().zip(pages) {
            let contents: Vec<Ref> = streams.iter().map(|_| ids()).collect();
            {
                let mut page = pdf.page(*page_id);
                page.parent(tree)
                    .media_box(Rect::new(0.0, 0.0, 100.0, 100.0));
                if let [only] = contents[..] {
                    page.contents(only);
                } else {
                    page.insert(Name(b"Contents"))
                        .array()
                        .items(contents.clone());
                }
                let mut res = page.resources();
                res.fonts().pair(Name(b"F1"), font);
                let mut xo = res.x_objects();
                xo.pair(Name(b"Im"), image);
                xo.pair(Name(b"Fm"), fm);
            }
            for (id, stream) in contents.iter().zip(*streams) {
                pdf.stream(*id, stream.as_bytes());
            }
        }
        pdf.finish()
    }

    fn page(content: &str) -> Vec<u8> {
        doc(&[&[content]], None, Acro::None)
    }

    #[test]
    fn signed_files_are_skipped_and_forms_are_not() {
        let scan = &["q 100 0 0 100 0 0 cm /Im Do Q"][..];
        for (acro, expected) in [
            (Acro::None, Verdict::Go),
            (Acro::TextField, Verdict::Go),
            (Acro::Flags, skip(Reason::Signed)),
            (Acro::SigField, skip(Reason::Signed)),
            (Acro::InheritedSigField, skip(Reason::Signed)),
            (Acro::DocMdp, skip(Reason::Signed)),
        ] {
            let got = verdict("a.pdf", &doc(&[scan], None, acro));
            assert_eq!(got, expected, "{}", acro as u8);
        }
    }

    #[test]
    fn text_in_a_mode_other_than_3_is_real_text() {
        for content in [
            "BT /F1 12 Tf (SECRETWORD) Tj ET",
            "BT /F1 12 Tf [(SECRET) -20 (WORD)] TJ ET",
            "BT /F1 12 Tf <53454352> Tj ET",
            "BT /F1 12 Tf (SECRETWORD) ' ET",
            "BT /F1 12 Tf 1 2 (SECRETWORD) \" ET",
            "BT 0 Tr /F1 12 Tf (SECRETWORD) Tj ET",
            "BT 2 Tr /F1 12 Tf (SECRETWORD) Tj ET",
            "BT 7 Tr /F1 12 Tf (SECRETWORD) Tj ET",
            // The mode is graphics state: Q brings back the earlier one.
            "q BT 3 Tr (a) Tj ET Q BT /F1 12 Tf (SECRETWORD) Tj ET",
            // A later Tr changes the mode again.
            "3 Tr BT 0 Tr (a) Tj ET",
            // The string is "x) Tj 0 Tr (": its text cannot switch the mode.
            "3 Tr (x\\) Tj 0 Tr \\() Tj",
        ] {
            let expected = if content.starts_with("3 Tr (x") {
                // Drawn in mode 3.
                skip(Reason::InvisibleText)
            } else {
                skip(Reason::RealText)
            };
            assert_eq!(verdict("a.pdf", &page(content)), expected, "{content}");
        }
    }

    /// An OCR layer this project did not write, on a file with no marker.
    #[test]
    fn invisible_text_alone_is_a_layer_from_elsewhere() {
        for content in [
            "BT 3 Tr /F1 12 Tf (SECRETWORD) Tj ET",
            "3 Tr % 0 Tr (SECRET) Tj\nBT (a) Tj ET",
            "3 Tr BT (a(b)c) Tj ET",
            "3 Tr BT <30205472> Tj ET",
            "3 Tr BT [(a) 5 (b)] TJ ET",
        ] {
            let got = verdict("a.pdf", &page(content));
            assert_eq!(got, skip(Reason::InvisibleText), "{content}");
        }
    }

    #[test]
    fn what_shows_no_text_goes() {
        for content in [
            "BT /F1 12 Tf () Tj ET",
            // Inside an inline image, bytes are not operators.
            "q BI /W 15 /H 1 /BPC 8 /CS /G ID (SECRETWORD) Tj\nEI Q 3 Tr",
            "q 10 0 0 10 0 0 cm BI /W 2 /H 1 /BPC 8 /CS /G ID \x00\x01 EI Q",
        ] {
            assert_eq!(verdict("a.pdf", &page(content)), Verdict::Go, "{content}");
        }
    }

    #[test]
    fn the_mode_carries_across_the_parts_of_the_contents() {
        let two = |a: &str, b: &str| doc(&[&[a, b]], None, Acro::None);
        assert_eq!(
            verdict("a.pdf", &two("3 Tr BT /F1 12 Tf", "(SECRETWORD) Tj ET")),
            skip(Reason::InvisibleText)
        );
        assert_eq!(
            verdict("a.pdf", &two("q 0 Tr BT /F1 12 Tf", "(SECRETWORD) Tj ET Q")),
            skip(Reason::RealText)
        );
    }

    #[test]
    fn text_in_a_form_xobject_counts_and_inherits_the_mode() {
        let form = "BT /F1 12 Tf (SECRETWORD) Tj ET";
        let with = |content: &str| verdict("a.pdf", &doc(&[&[content]], Some(form), Acro::None));
        assert_eq!(with("/Fm Do"), skip(Reason::RealText));
        assert_eq!(with("3 Tr /Fm Do"), skip(Reason::InvisibleText));
        assert_eq!(with("q 3 Tr Q /Fm Do"), skip(Reason::RealText));
        // A form that draws itself ends.
        let looping = "3 Tr /Fm Do";
        assert_eq!(
            verdict("a.pdf", &doc(&[&["/Fm Do"]], Some(looping), Acro::None)),
            Verdict::Go
        );
    }

    #[test]
    fn real_text_on_any_page_skips_the_whole_file() {
        let invisible = "BT 3 Tr /F1 12 Tf (a) Tj ET";
        let real = "BT /F1 12 Tf (SECRETWORD) Tj ET";
        assert_eq!(
            verdict(
                "a.pdf",
                &doc(&[&[invisible], &[invisible]], None, Acro::None)
            ),
            skip(Reason::InvisibleText)
        );
        let mixed = verdict("a.pdf", &doc(&[&[invisible], &[real]], None, Acro::None));
        assert_eq!(mixed, skip(Reason::RealText));
        // The page's mode does not leak into the next page.
        assert_eq!(
            verdict("a.pdf", &doc(&[&["3 Tr"], &[real]], None, Acro::None)),
            skip(Reason::RealText)
        );
    }

    #[test]
    fn no_message_carries_text_from_the_document() {
        let Verdict::Skip(reason) = verdict("a.pdf", &page("BT /F1 12 Tf (SECRETWORD) Tj ET"))
        else {
            panic!("expected a skip");
        };
        assert!(!format!("{reason} {reason:?}").contains("SECRETWORD"));
    }
}
