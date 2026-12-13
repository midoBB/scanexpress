//! Incremental update of an existing PDF (TRUTH.md §16.2).
//!
//! The original bytes are never touched: new and changed objects, a classic
//! cross-reference section with "/Prev" and a trailer go after the last
//! "%%EOF". A classic section may follow an xref stream (readers take the
//! entry of the newest section), and a hybrid file's "/XRefStm" stays reachable
//! through "/Prev".
//!
//! Reading is MuPDF's (already linked for page rendering, ticket 26): it
//! resolves xref streams, object streams and the "/Prev" chain. Nothing here
//! hand-parses more than the last "startxref".

use std::collections::{BTreeMap, HashSet};

use anyhow::{Context, Result, bail, ensure};
use flate2::{Compression, write::ZlibEncoder};
use jiff::Timestamp;
use mupdf::pdf::{PdfDocument, PdfObject};
use pdf_writer::{Chunk, Filter, Ref};
use sha2::{Digest, Sha256};
use std::io::Write;

/// "/Info" key: version and time of the layer.
pub(super) const MARKER: &str = "ScanExpressOCR";
/// "/Info" key: the length of the original file, where "strip" cuts.
pub(super) const BASE: &str = "ScanExpressOCRBase";
/// "/Info" key: SHA-256 of those bytes, in hex.
pub(super) const HASH: &str = "ScanExpressOCRHash";
/// "/Info" keys that "inbox-ocr" wrote: its marker, and the original's length.
pub(super) const INBOX: &str = "InboxOCR";
pub(super) const INBOX_BASE: &str = "InboxOCRBase";
/// Every key that says a file has a layer.
const LAYER_KEYS: [&str; 5] = [MARKER, BASE, HASH, INBOX, INBOX_BASE];

/// A page's own geometry, as the page tree gives it (inherited values
/// resolved). Boxes are as written, not normalised.
#[derive(Debug, Clone, PartialEq)]
pub struct Geometry {
    pub media_box: [f32; 4],
    pub crop_box: [f32; 4],
    /// 0, 90, 180 or 270.
    pub rotate: i32,
    pub user_unit: f32,
}

/// What goes on top of one page. The page's "/Contents" becomes
/// [before, old streams..., after]; a "before" of "q" lets "after" start with
/// "Q" and so undo whatever the old content left in the graphics state.
pub struct Overlay {
    /// Content to run before the page's own; empty for none.
    pub before: Vec<u8>,
    pub after: Vec<u8>,
    /// Fonts for the page's "/Resources /Font": name (no slash) and object.
    pub fonts: Vec<(String, Ref)>,
}

struct PageObject {
    number: u32,
    dict: PdfObject,
}

struct Placed {
    before: Option<Ref>,
    after: Ref,
    fonts: Vec<(String, Ref)>,
}

pub struct Update {
    original: Vec<u8>,
    doc: PdfDocument,
    pages: Vec<PageObject>,
    geometry: Vec<Geometry>,
    prev: usize,
    first_new: u32,
    next: u32,
    nonzero_generation: HashSet<u32>,
    appended: Vec<u8>,
    offsets: BTreeMap<u32, usize>,
    placed: BTreeMap<usize, Placed>,
}

impl Update {
    /// Reads "original", refusing what cannot be extended safely: not a PDF,
    /// encrypted, damaged (MuPDF would have to repair it), or already marked.
    pub fn open(original: &[u8]) -> Result<Self> {
        let Parsed {
            doc,
            prev,
            next,
            pages,
            geometry,
        } = read(original)?;
        let update = Self {
            original: original.to_vec(),
            doc,
            pages,
            geometry,
            prev,
            first_new: next,
            next,
            nonzero_generation: nonzero_generations(original),
            appended: if original.ends_with(b"\n") || original.ends_with(b"\r") {
                Vec::new()
            } else {
                b"\n".to_vec()
            },
            offsets: BTreeMap::new(),
            placed: BTreeMap::new(),
        };
        ensure!(
            update.info_value(MARKER)?.is_none() && update.info_value(BASE)?.is_none(),
            "already updated by ScanExpress"
        );
        Ok(update)
    }

    pub fn pages(&self) -> &[Geometry] {
        &self.geometry
    }

    /// A free object number.
    pub fn alloc(&mut self) -> Ref {
        let id = Ref::new(i32::try_from(self.next).expect("fewer than 2^31 objects"));
        self.next += 1;
        id
    }

    /// Writes the one object "id" (from "alloc") that "build" puts in a chunk.
    pub fn add(&mut self, id: Ref, build: impl FnOnce(&mut Chunk)) -> Result<()> {
        let mut chunk = Chunk::new();
        build(&mut chunk);
        ensure!(
            chunk.refs().map(Ref::get).eq([id.get()]),
            "a chunk must hold exactly object {}",
            id.get()
        );
        ensure!(
            (self.first_new..self.next).contains(&(id.get() as u32)),
            "object {} was not allocated by this update",
            id.get()
        );
        self.push(id.get() as u32, chunk.as_bytes())
    }

    /// Puts "overlay" on page "index" (zero-based) when "finish" runs.
    pub fn overlay(&mut self, index: usize, overlay: Overlay) -> Result<()> {
        ensure!(index < self.pages.len(), "no page {index}");
        ensure!(
            !self.placed.contains_key(&index),
            "page {index} already has an overlay"
        );
        let before = if overlay.before.is_empty() {
            None
        } else {
            Some(self.stream(&overlay.before)?)
        };
        let after = self.stream(&overlay.after)?;
        self.placed.insert(
            index,
            Placed {
                before,
                after,
                fonts: overlay.fonts,
            },
        );
        Ok(())
    }

    /// The updated file: the original bytes, then the update. Checked before it
    /// is returned: same pages, sizes and rotations, marker present.
    pub fn finish(mut self, version: &str, at: Timestamp) -> Result<Vec<u8>> {
        let placed = std::mem::take(&mut self.placed);
        for (index, placed) in &placed {
            let object = self.rewrite_page(*index, placed)?;
            self.push(self.pages[*index].number, &object)?;
        }

        let trailer = self.doc.trailer()?;
        let info_ref = trailer
            .get_dict("Info")?
            .filter(|i| i.is_indirect().unwrap_or(false));
        let info_number = match &info_ref {
            Some(info) => info.as_indirect()? as u32,
            None => self.alloc().get() as u32,
        };
        let info = self.rewrite_info(info_number, version, at)?;
        self.push(info_number, &info)?;

        let xref = self.original.len() + self.appended.len();
        let mut out = std::mem::take(&mut self.appended);
        write_xref(&mut out, &self.offsets);
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root ", self.next).as_bytes());
        put(&trailer.get_dict("Root")?.context("no /Root")?, &mut out)?;
        out.extend_from_slice(format!(" /Info {info_number} 0 R").as_bytes());
        if let Some(id) = trailer.get_dict("ID")? {
            out.extend_from_slice(b" /ID ");
            put(&id, &mut out)?;
        }
        out.extend_from_slice(
            format!(" /Prev {}>>\nstartxref\n{xref}\n%%EOF\n", self.prev).as_bytes(),
        );

        let base = self.original.len();
        let mut file = self.original;
        file.extend_from_slice(&out);
        verify(&file, base, &self.geometry)?;
        Ok(file)
    }
}

/// Why a marked file cannot be taken back to its original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unstrippable {
    /// The bytes before our base are not the ones the marker's hash is of,
    /// or the marker has no base.
    Mismatch,
    /// Our marker with no hash: a layer written before it kept one.
    NoHash,
    /// Something was appended after the layer: cutting would lose it.
    ChangedSince,
    /// No cut gives back an unmarked file with the same pages.
    NoOriginal,
}

/// The original that "bytes" was made from by adding a text layer, ours or
/// "inbox-ocr"'s: a prefix of it. A file with neither marker is its own
/// original. For --redo (§16.2).
pub fn strip(bytes: &[u8]) -> Result<&[u8], Unstrippable> {
    use Unstrippable::*;
    let file = read(bytes).map_err(|_| NoOriginal)?;
    let entry = |key| info_entry(&file.doc, key).map_err(|_| NoOriginal);
    let (base, hash) = (entry(BASE)?, entry(HASH)?);
    let ours = entry(MARKER)?.is_some() || base.is_some() || hash.is_some();
    // The cross-reference section the layer's own points back at: the last one
    // of the original. ("%%EOF" itself cannot be counted: a CMap ends in one.)
    let prev = file
        .doc
        .trailer()
        .and_then(|trailer| trailer.get_dict("Prev"))
        .ok()
        .flatten()
        .and_then(|prev| prev.as_int().ok())
        .and_then(|prev| usize::try_from(prev).ok());
    let base = if ours {
        let base = marker_base(&file.doc).ok().flatten().ok_or(Mismatch)?;
        let hash = hash.and_then(|h| h.as_string().ok()).ok_or(NoHash)?;
        let kept = bytes.get(..base).ok_or(Mismatch)?;
        if sha256(kept) != hash {
            return Err(Mismatch);
        }
        base
    } else {
        let base = entry(INBOX_BASE)?;
        if base.is_none() && entry(INBOX)?.is_none() {
            return Ok(bytes);
        }
        match base {
            // "inbox-ocr" wrote it as a string.
            Some(base) => base
                .as_string()
                .ok()
                .and_then(|s| s.parse().ok())
                .or_else(|| base.as_int().ok().and_then(|n| usize::try_from(n).ok())),
            None => prev.and_then(|prev| revision_end(bytes, prev)),
        }
        .ok_or(NoOriginal)?
    };
    let kept = bytes.get(..base).ok_or(NoOriginal)?;
    // One update after it, ending the file: a later one would point back at
    // the layer's cross-reference section instead.
    if !bytes.trim_ascii_end().ends_with(EOF) || prev.is_none() || last_startxref(kept).ok() != prev
    {
        return Err(ChangedSince);
    }
    let original = read(kept).map_err(|_| NoOriginal)?;
    for key in LAYER_KEYS {
        if info_entry(&original.doc, key)
            .map_err(|_| NoOriginal)?
            .is_some()
        {
            return Err(NoOriginal);
        }
    }
    if original.pages.len() != file.pages.len() {
        return Err(NoOriginal);
    }
    Ok(kept)
}

const EOF: &[u8] = b"%%EOF";

/// Where the revision whose cross-reference section is at "xref" ends, its
/// line break included: the fallback for a marker without "/InboxOCRBase".
fn revision_end(bytes: &[u8], xref: usize) -> Option<usize> {
    let rest = bytes.get(xref..)?;
    let at = rest.windows(EOF.len()).position(|window| window == EOF)?;
    let mut end = xref + at + EOF.len();
    while bytes.get(end).is_some_and(|b| matches!(b, b'\r' | b'\n')) {
        end += 1;
    }
    Some(end)
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Why a file cannot be read as a PDF to extend (ticket 29 turns these into
/// skip reasons; "Update::open" shows them as errors).
#[derive(Debug, thiserror::Error)]
pub(super) enum Unfit {
    #[error("not a PDF: no header at byte 0")]
    NotPdf,
    #[error("encrypted PDFs are not updated")]
    Encrypted,
    #[error("damaged or unreadable PDF: {0}")]
    Damaged(String),
}

pub(super) struct Parsed {
    pub doc: PdfDocument,
    pub prev: usize,
    pub next: u32,
    pages: Vec<PageObject>,
    geometry: Vec<Geometry>,
}

impl Parsed {
    /// Each page's dictionary, in order.
    pub fn page_dicts(&self) -> impl Iterator<Item = &PdfObject> {
        self.pages.iter().map(|page| &page.dict)
    }
}

/// The checks every update starts with, shared with "inspect".
pub(super) fn read(original: &[u8]) -> Result<Parsed, Unfit> {
    if !original.starts_with(b"%PDF-") {
        return Err(Unfit::NotPdf);
    }
    read_inner(original).map_err(|e| match e.downcast::<Unfit>() {
        Ok(unfit) => unfit,
        Err(e) => Unfit::Damaged(format!("{e:#}")),
    })
}

fn read_inner(original: &[u8]) -> Result<Parsed> {
    let prev = last_startxref(original)?;
    let doc = PdfDocument::from_bytes(original).context("unreadable PDF")?;
    if doc.needs_password().unwrap_or(true) {
        return Err(Unfit::Encrypted.into());
    }
    let trailer = doc.trailer()?;
    if trailer.get_dict("Encrypt")?.is_some() {
        return Err(Unfit::Encrypted.into());
    }
    let size = trailer
        .get_dict("Size")?
        .map(|size| size.as_int())
        .transpose()?
        .unwrap_or(0)
        .max(0) as u32;
    let next = size.max(doc.xref_len()? as u32);
    ensure!(
        trailer.get_dict("Root")?.is_some(),
        "no /Root in the trailer"
    );
    let (pages, geometry) = read_pages(&doc)?;
    Ok(Parsed {
        doc,
        prev,
        next,
        pages,
        geometry,
    })
}

/// An "/Info" entry of the newest trailer, resolved.
pub(super) fn info_entry(doc: &PdfDocument, key: &str) -> Result<Option<PdfObject>> {
    let trailer = doc.trailer()?;
    let Some(info) = trailer.get_dict("Info")? else {
        return Ok(None);
    };
    match deref(&info)? {
        Some(info) if info.is_dict()? => info.get_dict(key).map_err(Into::into),
        _ => Ok(None),
    }
}

impl Update {
    fn info_value(&self, key: &str) -> Result<Option<PdfObject>> {
        info_entry(&self.doc, key)
    }

    fn push(&mut self, number: u32, object: &[u8]) -> Result<()> {
        ensure!(
            !self.nonzero_generation.contains(&number),
            "object {number} has a non-zero generation: not supported"
        );
        let offset = self.original.len() + self.appended.len();
        ensure!(
            self.offsets.insert(number, offset).is_none(),
            "object {number} written twice"
        );
        self.appended.extend_from_slice(object);
        Ok(())
    }

    fn stream(&mut self, data: &[u8]) -> Result<Ref> {
        let id = self.alloc();
        let mut zlib = ZlibEncoder::new(Vec::new(), Compression::default());
        zlib.write_all(data)?;
        let packed = zlib.finish()?;
        self.add(id, |chunk| {
            chunk.stream(id, &packed).filter(Filter::FlateDecode);
        })?;
        Ok(id)
    }

    fn rewrite_page(&self, index: usize, placed: &Placed) -> Result<Vec<u8>> {
        let page = &self.pages[index];
        let mut out = format!("{} 0 obj\n<<", page.number).into_bytes();
        put_entries(&page.dict, &[b"Contents", b"Resources"], &mut out)?;

        // Contents: [before] + the old streams + [after].
        out.extend_from_slice(b" /Contents [");
        let mut refs: Vec<String> = Vec::new();
        refs.extend(placed.before.map(|r| format!("{} 0 R", r.get())));
        if let Some(old) = page.dict.get_dict("Contents")? {
            let target = deref(&old)?;
            match target {
                Some(array) if array.is_array()? => {
                    for i in 0..array.len()? {
                        let item = array.get_array(i as i32)?.context("contents item")?;
                        ensure!(
                            item.is_indirect()?,
                            "a /Contents array item is not a reference"
                        );
                        refs.push(format!("{} 0 R", item.as_indirect()?));
                    }
                }
                _ => {
                    ensure!(
                        old.is_indirect()?,
                        "/Contents is neither a stream nor an array"
                    );
                    refs.push(format!("{} 0 R", old.as_indirect()?));
                }
            }
        }
        refs.push(format!("{} 0 R", placed.after.get()));
        out.extend_from_slice(refs.join(" ").as_bytes());
        out.extend_from_slice(b"]");

        // Resources: the effective ones (possibly inherited or shared), copied
        // into the page, with our fonts added.
        out.extend_from_slice(b" /Resources <<");
        let resources = page
            .dict
            .get_dict_inheritable("Resources")?
            .map(|r| deref(&r))
            .transpose()?
            .flatten()
            .filter(|r| r.is_dict().unwrap_or(false));
        let mut taken = HashSet::new();
        let mut old_fonts = None;
        if let Some(resources) = &resources {
            put_entries(resources, &[b"Font"], &mut out)?;
            old_fonts = resources
                .get_dict("Font")?
                .map(|f| deref(&f))
                .transpose()?
                .flatten()
                .filter(|f| f.is_dict().unwrap_or(false));
        }
        out.extend_from_slice(b" /Font <<");
        if let Some(fonts) = &old_fonts {
            put_entries(fonts, &[], &mut out)?;
            for i in 0..fonts.dict_len()? {
                taken.insert(
                    fonts
                        .get_dict_key(i as i32)?
                        .context("font key")?
                        .as_name()?,
                );
            }
        }
        for (name, font) in &placed.fonts {
            ensure!(
                taken.insert(name.as_bytes().to_vec()),
                "font name /{name} is already used on page {index}"
            );
            out.push(b' ');
            put_name(name.as_bytes(), &mut out);
            out.extend_from_slice(format!(" {} 0 R", font.get()).as_bytes());
        }
        out.extend_from_slice(b" >> >> >>\nendobj\n");
        Ok(out)
    }

    fn rewrite_info(&self, number: u32, version: &str, at: Timestamp) -> Result<Vec<u8>> {
        let mut out = format!("{number} 0 obj\n<<").into_bytes();
        let trailer = self.doc.trailer()?;
        if let Some(info) = trailer
            .get_dict("Info")?
            .map(|i| deref(&i))
            .transpose()?
            .flatten()
            && info.is_dict()?
        {
            put_entries(&info, &[], &mut out)?;
        }
        let base = i32::try_from(self.original.len()).context("a file of 2 GiB or more")?;
        let value = format!("scanexpress {version} {at}");
        out.extend_from_slice(format!(" /{MARKER} ").as_bytes());
        put_string(value.as_bytes(), &mut out);
        let hash = sha256(&self.original);
        out.extend_from_slice(format!(" /{BASE} {base} /{HASH} ({hash}) >>\nendobj\n").as_bytes());
        Ok(out)
    }
}

fn read_pages(doc: &PdfDocument) -> Result<(Vec<PageObject>, Vec<Geometry>)> {
    let root = doc.trailer()?.get_dict("Root")?.context("no /Root")?;
    let root = deref(&root)?.context("/Root is missing")?;
    let tree = root.get_dict("Pages")?.context("no /Pages")?;
    let mut pages = Vec::new();
    collect(&tree, &mut pages, &mut HashSet::new())?;
    ensure!(
        pages.len() as i32 == doc.page_count()?,
        "the page tree is damaged: {} pages found, {} counted",
        pages.len(),
        doc.page_count()?
    );
    let geometry = pages.iter().map(geometry).collect::<Result<_>>()?;
    Ok((pages, geometry))
}

fn collect(node: &PdfObject, pages: &mut Vec<PageObject>, seen: &mut HashSet<i32>) -> Result<()> {
    ensure!(node.is_indirect()?, "a page tree node is not a reference");
    let number = node.as_indirect()?;
    ensure!(seen.insert(number), "the page tree loops");
    let dict = deref(node)?.context("a page tree node is missing")?;
    ensure!(dict.is_dict()?, "a page tree node is not a dictionary");
    let kids = dict
        .get_dict("Kids")?
        .map(|k| deref(&k))
        .transpose()?
        .flatten();
    match kids {
        Some(kids) if kids.is_array()? => {
            for i in 0..kids.len()? {
                collect(&kids.get_array(i as i32)?.context("kid")?, pages, seen)?;
            }
        }
        _ => pages.push(PageObject {
            number: number as u32,
            dict,
        }),
    }
    Ok(())
}

fn geometry(page: &PageObject) -> Result<Geometry> {
    let inherited = |key: &str| -> Result<Option<PdfObject>> {
        page.dict
            .get_dict_inheritable(key)?
            .map(|v| deref(&v))
            .transpose()
            .map(Option::flatten)
    };
    let media_box = rect(&inherited("MediaBox")?.context("a page has no /MediaBox")?)?;
    let crop_box = match inherited("CropBox")? {
        Some(crop) => rect(&crop)?,
        None => media_box,
    };
    let rotate = match inherited("Rotate")? {
        Some(r) => r.as_int()?.rem_euclid(360),
        None => 0,
    };
    let user_unit = match page
        .dict
        .get_dict("UserUnit")?
        .map(|v| deref(&v))
        .transpose()?
        .flatten()
    {
        Some(unit) => unit.as_float()?,
        None => 1.0,
    };
    Ok(Geometry {
        media_box,
        crop_box,
        rotate,
        user_unit,
    })
}

fn rect(array: &PdfObject) -> Result<[f32; 4]> {
    ensure!(
        array.is_array()? && array.len()? == 4,
        "a box is not four numbers"
    );
    let mut out = [0.0; 4];
    for (i, slot) in out.iter_mut().enumerate() {
        let item = array.get_array(i as i32)?.context("box item")?;
        *slot = deref(&item)?.context("box item")?.as_float()?;
    }
    Ok(out)
}

/// The object a reference points to; a direct object as itself; null as None.
pub(super) fn deref(object: &PdfObject) -> Result<Option<PdfObject>> {
    let target = if object.is_indirect()? {
        object.resolve()?
    } else {
        Some(object.clone())
    };
    Ok(target.filter(|t| !t.is_null().unwrap_or(true)))
}

fn marker_base(doc: &PdfDocument) -> Result<Option<usize>> {
    let trailer = doc.trailer()?;
    let Some(info) = trailer
        .get_dict("Info")?
        .map(|i| deref(&i))
        .transpose()?
        .flatten()
    else {
        return Ok(None);
    };
    if !info.is_dict()? {
        return Ok(None);
    }
    let base = info
        .get_dict(BASE)?
        .map(|b| deref(&b))
        .transpose()?
        .flatten();
    Ok(base
        .map(|b| b.as_int())
        .transpose()?
        .map(|b| b.max(0) as usize))
}

/// The offset after the last "startxref", checked to point at a section.
fn last_startxref(bytes: &[u8]) -> Result<usize> {
    let tail = &bytes[bytes.len().saturating_sub(2048)..];
    let at = tail
        .windows(9)
        .rposition(|w| w == b"startxref")
        .context("no startxref near the end of the file")?;
    let digits: Vec<u8> = tail[at + 9..]
        .trim_ascii_start()
        .iter()
        .copied()
        .take_while(u8::is_ascii_digit)
        .collect();
    let offset: usize = std::str::from_utf8(&digits)?
        .parse()
        .context("startxref has no offset")?;
    ensure!(offset < bytes.len(), "startxref points outside the file");
    let section = bytes[offset..].trim_ascii_start();
    ensure!(
        section.starts_with(b"xref") || section.first().is_some_and(u8::is_ascii_digit),
        "startxref does not point at a cross-reference section: the file is damaged"
    );
    Ok(offset)
}

/// Object numbers written with a generation other than 0 ("N G obj").
fn nonzero_generations(bytes: &[u8]) -> HashSet<u32> {
    let mut found = HashSet::new();
    for (at, _) in bytes.windows(4).enumerate().filter(|(_, w)| *w == b" obj") {
        let head = &bytes[..at];
        let gen_start = head
            .iter()
            .rposition(|b| !b.is_ascii_digit())
            .map_or(0, |p| p + 1);
        let Some(gen_text) = head.get(gen_start..).filter(|g| !g.is_empty()) else {
            continue;
        };
        if gen_text.iter().all(|&b| b == b'0') {
            continue;
        }
        let before = &head[..gen_start];
        if before.last() != Some(&b' ') {
            continue;
        }
        let before = &before[..before.len() - 1];
        let num_start = before
            .iter()
            .rposition(|b| !b.is_ascii_digit())
            .map_or(0, |p| p + 1);
        let at_line_start = num_start == 0 || matches!(before[num_start - 1], b'\n' | b'\r');
        if at_line_start
            && let Ok(n) = std::str::from_utf8(&before[num_start..])
            && let Ok(n) = n.parse()
        {
            found.insert(n);
        }
    }
    found
}

fn write_xref(out: &mut Vec<u8>, offsets: &BTreeMap<u32, usize>) {
    out.extend_from_slice(b"xref\n");
    let numbers: Vec<u32> = offsets.keys().copied().collect();
    let mut start = 0;
    while start < numbers.len() {
        let mut end = start + 1;
        while end < numbers.len() && numbers[end] == numbers[end - 1] + 1 {
            end += 1;
        }
        out.extend_from_slice(format!("{} {}\n", numbers[start], end - start).as_bytes());
        for number in &numbers[start..end] {
            out.extend_from_slice(format!("{:010} 00000 n \n", offsets[number]).as_bytes());
        }
        start = end;
    }
}

pub fn verify(file: &[u8], base: usize, before: &[Geometry]) -> Result<()> {
    let doc = PdfDocument::from_bytes(file).context("the updated file does not parse")?;
    let (_, after) = read_pages(&doc)?;
    ensure!(
        after == before,
        "the update changed the pages' count, sizes or rotations"
    );
    ensure!(
        marker_base(&doc)? == Some(base),
        "the marker is missing from the updated file"
    );
    Ok(())
}

fn put(object: &PdfObject, out: &mut Vec<u8>) -> Result<()> {
    if object.is_indirect()? {
        out.extend_from_slice(format!("{} 0 R", object.as_indirect()?).as_bytes());
    } else if object.is_null()? {
        out.extend_from_slice(b"null");
    } else if object.is_bool()? {
        out.extend_from_slice(if object.as_bool()? { b"true" } else { b"false" });
    } else if object.is_int()? {
        out.extend_from_slice(object.as_int()?.to_string().as_bytes());
    } else if object.is_real()? {
        let value = object.as_float()?;
        ensure!(value.is_finite(), "a non-finite number");
        out.extend_from_slice(value.to_string().as_bytes());
    } else if object.is_name()? {
        put_name(&object.as_name()?, out);
    } else if object.is_string()? {
        put_string(&object.as_bytes()?, out);
    } else if object.is_array()? {
        out.push(b'[');
        for i in 0..object.len()? {
            if i > 0 {
                out.push(b' ');
            }
            put(&object.get_array(i as i32)?.context("array item")?, out)?;
        }
        out.push(b']');
    } else if object.is_dict()? {
        out.extend_from_slice(b"<<");
        for i in 0..object.dict_len()? {
            out.push(b' ');
            put_name(
                &object.get_dict_key(i as i32)?.context("key")?.as_name()?,
                out,
            );
            out.push(b' ');
            put(&object.get_dict_val(i as i32)?.context("value")?, out)?;
        }
        out.extend_from_slice(b" >>");
    } else {
        bail!("an object that cannot be copied");
    }
    Ok(())
}

/// Writes " /Key value" for each entry of "dict" whose key is not in "skip".
fn put_entries(dict: &PdfObject, skip: &[&[u8]], out: &mut Vec<u8>) -> Result<()> {
    for i in 0..dict.dict_len()? {
        let key = dict
            .get_dict_key(i as i32)?
            .context("dictionary key")?
            .as_name()?;
        if skip.contains(&key.as_slice()) {
            continue;
        }
        out.push(b' ');
        put_name(&key, out);
        out.push(b' ');
        put(
            &dict.get_dict_val(i as i32)?.context("dictionary value")?,
            out,
        )?;
    }
    Ok(())
}

fn put_name(name: &[u8], out: &mut Vec<u8>) {
    out.push(b'/');
    for &b in name {
        if b.is_ascii_graphic() && !b"#()<>[]{}/%".contains(&b) {
            out.push(b);
        } else {
            out.extend_from_slice(format!("#{b:02X}").as_bytes());
        }
    }
}

fn put_string(bytes: &[u8], out: &mut Vec<u8>) {
    out.push(b'<');
    for b in bytes {
        out.extend_from_slice(format!("{b:02X}").as_bytes());
    }
    out.push(b'>');
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, fs, path::Path, process::Command};

    use jiff::Timestamp;
    use pdf_writer::{Name, Pdf, Rect, Ref};

    use super::*;

    #[derive(Clone, Copy)]
    enum Contents {
        One,
        DirectArray,
        IndirectArray,
    }

    /// Two pages: A (200x300) and B (400x200, rotated 90, crop box off the
    /// origin). Both draw "BASE" in Helvetica-Bold named F1.
    fn base(contents: Contents, inherited: bool) -> Vec<u8> {
        let (catalog, tree, font) = (Ref::new(1), Ref::new(2), Ref::new(3));
        let pages = [Ref::new(4), Ref::new(5)];
        let streams = [[Ref::new(6), Ref::new(7)], [Ref::new(8), Ref::new(9)]];
        let array = Ref::new(10);
        let mut pdf = Pdf::new();
        pdf.catalog(catalog).pages(tree);
        pdf.type1_font(font).base_font(Name(b"Helvetica-Bold"));
        {
            let mut node = pdf.pages(tree);
            node.kids(pages).count(2);
            if inherited {
                node.media_box(Rect::new(0.0, 0.0, 200.0, 300.0));
                node.resources().fonts().pair(Name(b"F1"), font);
            }
        }
        for (i, id) in pages.iter().enumerate() {
            let mut page = pdf.page(*id);
            page.parent(tree);
            if !inherited || i == 1 {
                let media = if i == 0 {
                    Rect::new(0.0, 0.0, 200.0, 300.0)
                } else {
                    Rect::new(0.0, 0.0, 400.0, 200.0)
                };
                page.media_box(media);
            }
            if !inherited {
                page.resources().fonts().pair(Name(b"F1"), font);
            }
            if i == 1 {
                page.crop_box(Rect::new(10.0, 10.0, 300.0, 190.0));
                page.rotate(90);
            }
            match (contents, i) {
                (Contents::DirectArray, 0) => {
                    page.insert(Name(b"Contents")).array().items(streams[0]);
                }
                (Contents::IndirectArray, 0) => {
                    page.contents(array);
                }
                _ => {
                    page.contents(streams[i][0]);
                }
            }
        }
        let draw = |text: &str| format!("BT /F1 12 Tf 20 100 Td ({text}) Tj ET\n").into_bytes();
        pdf.stream(streams[0][0], &draw("BASE"));
        pdf.stream(streams[0][1], b"0.5 g 10 10 20 20 re f\n");
        pdf.stream(streams[1][0], &draw("BASE"));
        pdf.stream(streams[1][1], b"");
        pdf.indirect(array)
            .array()
            .items([streams[0][0], streams[0][1]]);
        pdf.finish()
    }

    fn tool(program: &str, args: &[&str]) -> Option<(bool, String)> {
        let out = Command::new(program).args(args).output().ok()?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Some((out.status.success(), text))
    }

    fn qpdf(input: &Path, output: &Path, mode: &str) -> bool {
        tool(
            "qpdf",
            &[mode, input.to_str().unwrap(), output.to_str().unwrap()],
        )
        .is_some_and(|(ok, _)| ok)
    }

    fn geometry(path: &Path) -> String {
        let (ok, text) = tool(
            "pdfinfo",
            &["-f", "1", "-l", "99", "-box", path.to_str().unwrap()],
        )
        .expect("pdfinfo");
        assert!(ok, "pdfinfo: {text}");
        text.lines()
            .filter(|l| l.starts_with("Pages:") || l.starts_with("Page ") || l.contains("Box:"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Appends a text layer to every page of "input" and checks everything the
    /// ticket asks for.
    fn check(input: &[u8]) -> Vec<u8> {
        check_with(input, 2)
    }

    fn check_with(input: &[u8], pages: usize) -> Vec<u8> {
        let mut update = Update::open(input).unwrap();
        let font = update.alloc();
        update
            .add(font, |chunk| {
                chunk.type1_font(font).base_font(Name(b"Helvetica"));
            })
            .unwrap();
        for page in 0..update.pages().len() {
            update
                .overlay(
                    page,
                    Overlay {
                        before: b"q\n".to_vec(),
                        after: b"Q\nq\nBT 3 Tr /OCRF 12 Tf 20 50 Td (OCRTEXT) Tj ET\nQ\n".to_vec(),
                        fonts: vec![("OCRF".to_string(), font)],
                    },
                )
                .unwrap();
        }
        let at: Timestamp = "2026-12-11T12:00:00Z".parse().unwrap();
        let output = update.finish("0.1.0", at).unwrap();

        assert!(output.starts_with(input), "the input is not a prefix");
        assert_eq!(strip(&output), Ok(input), "strip is not exact");

        let dir = tempfile::tempdir().unwrap();
        let (before, after) = (dir.path().join("in.pdf"), dir.path().join("out.pdf"));
        fs::write(&before, input).unwrap();
        fs::write(&after, &output).unwrap();
        let (ok, text) = tool("qpdf", &["--check", after.to_str().unwrap()]).expect("qpdf");
        assert!(ok, "qpdf --check: {text}");
        assert_eq!(geometry(&before), geometry(&after));
        let ppm = dir.path().join("page");
        let (ok, text) = tool(
            "pdftoppm",
            &[
                "-r",
                "20",
                "-png",
                after.to_str().unwrap(),
                ppm.to_str().unwrap(),
            ],
        )
        .expect("pdftoppm");
        assert!(ok, "pdftoppm: {text}");
        let (ok, text) = tool("pdftotext", &[after.to_str().unwrap(), "-"]).expect("pdftotext");
        assert!(ok);
        assert!(
            text.matches("OCRTEXT").count() == pages,
            "layer text: {text:?}"
        );
        assert!(text.matches("BASE").count() == pages, "old text: {text:?}");
        output
    }

    fn have_tools() -> bool {
        let found = ["qpdf", "pdfinfo", "pdftoppm", "pdftotext"]
            .iter()
            .all(|t| {
                Command::new(t)
                    .arg("-v")
                    .output()
                    .or_else(|_| Command::new(t).arg("--version").output())
                    .is_ok()
            });
        if !found {
            eprintln!("skipped: qpdf or poppler is not installed");
        }
        found
    }

    #[test]
    fn classic_xref_and_one_stream() {
        if have_tools() {
            check(&base(Contents::One, false));
        }
    }

    #[test]
    fn contents_as_direct_and_indirect_arrays() {
        if have_tools() {
            check(&base(Contents::DirectArray, false));
            check(&base(Contents::IndirectArray, false));
        }
    }

    #[test]
    fn inherited_resources_and_media_box() {
        if have_tools() {
            check(&base(Contents::One, true));
            check(&base(Contents::DirectArray, true));
        }
    }

    #[test]
    fn xref_stream_and_object_streams() {
        if !have_tools() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (plain, packed) = (dir.path().join("a.pdf"), dir.path().join("b.pdf"));
        for inherited in [false, true] {
            fs::write(&plain, base(Contents::DirectArray, inherited)).unwrap();
            assert!(qpdf(&plain, &packed, "--object-streams=generate"));
            let bytes = fs::read(&packed).unwrap();
            assert!(String::from_utf8_lossy(&bytes).contains("/ObjStm"));
            check(&bytes);
        }
    }

    #[test]
    fn file_already_updated_once() {
        if !have_tools() {
            return;
        }
        let input = base(Contents::One, false);
        // An earlier update, written by hand: a new /Info object, the way a
        // viewer that sets a title would add one.
        let prev = {
            let text = String::from_utf8_lossy(&input).into_owned();
            let at = text.rfind("startxref").unwrap();
            text[at + 10..].lines().next().unwrap().trim().to_string()
        };
        let mut updated = input.clone();
        let at = updated.len();
        updated.extend_from_slice(b"11 0 obj\n<< /Title (Scan) >>\nendobj\n");
        let xref = updated.len();
        updated.extend_from_slice(
            format!(
                "xref\n11 1\n{at:010} 00000 n \ntrailer\n<< /Size 12 /Root 1 0 R /Info 11 0 R /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n"
            )
            .as_bytes(),
        );
        let out = check(&updated);
        assert!(String::from_utf8_lossy(&out).contains("/Title (Scan)"));
    }

    /// A hybrid-reference file: a classic table whose trailer has /XRefStm,
    /// the font living in an object stream that only the stream's table lists.
    #[test]
    fn hybrid_reference_file() {
        if !have_tools() {
            return;
        }
        let mut pdf = b"%PDF-1.5\n".to_vec();
        let mut at = BTreeMap::new();
        let mut object = |pdf: &mut Vec<u8>, number: u32, body: &str| {
            at.insert(number, pdf.len());
            pdf.extend_from_slice(format!("{number} 0 obj\n{body}\nendobj\n").as_bytes());
        };
        object(&mut pdf, 1, "<< /Type /Catalog /Pages 2 0 R >>");
        object(&mut pdf, 2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
        object(
            &mut pdf,
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        );
        let draw = "BT /F1 12 Tf 20 50 Td (BASE) Tj ET\n";
        object(
            &mut pdf,
            4,
            &format!("<< /Length {} >>\nstream\n{draw}endstream", draw.len()),
        );
        let packed = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>";
        let body = format!("5 0 {packed}");
        object(
            &mut pdf,
            6,
            &format!(
                "<< /Type /ObjStm /N 1 /First 4 /Length {} >>\nstream\n{body}\nendstream",
                body.len() + 1
            ),
        );
        let stream_at = pdf.len();
        pdf.extend_from_slice(
            b"7 0 obj\n<< /Type /XRef /Size 8 /W [1 2 1] /Index [5 1] /Length 4 >>\nstream\n\x02\x00\x06\x00\nendstream\nendobj\n",
        );
        let table = pdf.len();
        // Object 5 is left out of the table: only the stream's table has it.
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for n in 1..5u32 {
            pdf.extend_from_slice(format!("{:010} 00000 n \n", at[&n]).as_bytes());
        }
        pdf.extend_from_slice(
            format!("6 2\n{:010} 00000 n \n{stream_at:010} 00000 n \n", at[&6]).as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 8 /Root 1 0 R /XRefStm {stream_at} >>\nstartxref\n{table}\n%%EOF\n").as_bytes(),
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hybrid.pdf");
        fs::write(&path, &pdf).unwrap();
        let (ok, text) = tool("pdftotext", &[path.to_str().unwrap(), "-"]).unwrap();
        assert!(
            ok && text.contains("BASE"),
            "the fixture itself is not valid: {text:?}"
        );
        check_with(&pdf, 1);
    }

    #[test]
    fn input_without_trailing_newline() {
        if have_tools() {
            let mut input = base(Contents::One, false);
            while input.last().is_some_and(|b| b.is_ascii_whitespace()) {
                input.pop();
            }
            check(&input);
        }
    }

    #[test]
    fn refuses_a_file_already_marked() {
        let input = base(Contents::One, false);
        let at: Timestamp = "2026-12-11T12:00:00Z".parse().unwrap();
        let once = Update::open(&input).unwrap().finish("0.1.0", at).unwrap();
        assert!(Update::open(&once).is_err());
    }

    #[test]
    fn refuses_what_it_cannot_append_to() {
        assert!(Update::open(b"not a pdf").is_err());
        let input = base(Contents::One, false);
        assert!(Update::open(&input[..input.len() / 2]).is_err());
        assert_eq!(strip(&input), Ok(&input[..]), "no marker, nothing to strip");
    }

    #[test]
    fn page_geometry_is_read() {
        let update = Update::open(&base(Contents::One, true)).unwrap();
        let pages = update.pages();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].media_box, [0.0, 0.0, 200.0, 300.0]);
        assert_eq!(pages[0].crop_box, [0.0, 0.0, 200.0, 300.0]);
        assert_eq!(pages[0].rotate, 0);
        assert_eq!(pages[1].media_box, [0.0, 0.0, 400.0, 200.0]);
        assert_eq!(pages[1].crop_box, [10.0, 10.0, 300.0, 190.0]);
        assert_eq!(pages[1].rotate, 90);
        assert_eq!(pages[1].user_unit, 1.0);
    }
}
