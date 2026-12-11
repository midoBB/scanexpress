//! The embedded DejaVuSans of the invisible text layer (TRUTH.md §15.5).
//!
//! Type0 with Identity-H: a string is a run of two-byte glyph ids, which the
//! font's own cmap gives for each character. A character the font has no
//! glyph for is left out, and so is absent from the text layer.

use std::{collections::BTreeMap, io::Write};

use anyhow::{Context, Result};
use flate2::{Compression, write::ZlibEncoder};
use pdf_writer::{
    Chunk, Filter, Finish, Name, Pdf, Rect, Ref, Str,
    types::{FontFlags, SystemInfo, UnicodeCmap},
};
use ttf_parser::{Face, GlyphId};

/// The whole font file, never subset (§1). Its licence is
/// `licenses/DejaVu-LICENSE.txt`.
const DEJAVU_SANS: &[u8] = include_bytes!("../../fonts/DejaVuSans.ttf");

/// The resource name of the font on a page.
pub const NAME: Name<'static> = Name(b"Text");

const BASE_FONT: Name<'static> = Name(b"DejaVuSans");

pub struct Font {
    face: Face<'static>,
}

/// A line as glyphs: the string to show, and how wide it is at size 1.
pub struct Run {
    pub glyphs: Vec<u8>,
    pub width: f32,
}

impl Font {
    pub fn load() -> Result<Self> {
        let face = Face::parse(DEJAVU_SANS, 0).context("cannot read the embedded font")?;
        Ok(Self { face })
    }

    /// `text` as glyph ids (big-endian pairs), recording each in `used` with
    /// the character it stands for.
    pub fn run(&self, text: &str, used: &mut BTreeMap<u16, char>) -> Run {
        let units = f32::from(self.face.units_per_em());
        let mut run = Run {
            glyphs: Vec::new(),
            width: 0.0,
        };
        for c in text.chars() {
            let Some(glyph) = self.face.glyph_index(c) else {
                continue;
            };
            let advance = self.face.glyph_hor_advance(glyph).unwrap_or(0);
            run.glyphs.extend(glyph.0.to_be_bytes());
            run.width += f32::from(advance) / units;
            used.entry(glyph.0).or_insert(c);
        }
        run
    }

    /// Writes the font's objects into `pdf`: `ids.font` is the one pages
    /// refer to.
    pub fn write(&self, pdf: &mut Pdf, ids: &FontIds, used: &BTreeMap<u16, char>) -> Result<()> {
        for part in Part::ALL {
            self.write_part(pdf, ids, part, used)?;
        }
        Ok(())
    }

    /// One object of the font, so that a caller which writes one object at a
    /// time (an incremental update) can place each.
    pub fn write_part(
        &self,
        pdf: &mut Chunk,
        ids: &FontIds,
        part: Part,
        used: &BTreeMap<u16, char>,
    ) -> Result<()> {
        let face = &self.face;
        let units = f32::from(face.units_per_em());
        let per_mille = |value: f32| value * 1000.0 / units;
        match part {
            Part::Type0 => {
                let mut type0 = pdf.type0_font(ids.font);
                type0.base_font(BASE_FONT);
                type0.encoding_predefined(Name(b"Identity-H"));
                type0.descendant_font(ids.descendant);
                type0.to_unicode(ids.to_unicode);
                type0.finish();
            }
            Part::Descendant => {
                let mut cid = pdf.cid_font(ids.descendant);
                cid.subtype(pdf_writer::types::CidFontType::Type2);
                cid.base_font(BASE_FONT);
                cid.system_info(SystemInfo {
                    registry: Str(b"Adobe"),
                    ordering: Str(b"Identity"),
                    supplement: 0,
                });
                cid.font_descriptor(ids.descriptor);
                cid.cid_to_gid_map_predefined(Name(b"Identity"));
                let mut widths = cid.widths();
                for &glyph in used.keys() {
                    let advance = face.glyph_hor_advance(GlyphId(glyph)).unwrap_or(0);
                    widths.consecutive(glyph, [per_mille(f32::from(advance))]);
                }
                widths.finish();
                cid.finish();
            }
            Part::Descriptor => {
                let bounds = face.global_bounding_box();
                let mut descriptor = pdf.font_descriptor(ids.descriptor);
                descriptor
                    .name(BASE_FONT)
                    .flags(FontFlags::NON_SYMBOLIC)
                    .bbox(Rect::new(
                        per_mille(bounds.x_min.into()),
                        per_mille(bounds.y_min.into()),
                        per_mille(bounds.x_max.into()),
                        per_mille(bounds.y_max.into()),
                    ))
                    .italic_angle(0.0)
                    .ascent(per_mille(face.ascender().into()))
                    .descent(per_mille(face.descender().into()))
                    .cap_height(per_mille(
                        face.capital_height().unwrap_or(face.ascender()).into(),
                    ))
                    .stem_v(80.0)
                    .font_file2(ids.file);
                descriptor.finish();
            }
            Part::File => {
                let mut zlib = ZlibEncoder::new(Vec::new(), Compression::default());
                zlib.write_all(DEJAVU_SANS)?;
                let compressed = zlib.finish()?;
                let mut stream = pdf.stream(ids.file, &compressed);
                stream.filter(Filter::FlateDecode);
                stream.pair(Name(b"Length1"), i32::try_from(DEJAVU_SANS.len())?);
                stream.finish();
            }
            Part::ToUnicode => {
                let mut cmap = UnicodeCmap::new(
                    Name(b"Adobe-Identity-UCS"),
                    SystemInfo {
                        registry: Str(b"Adobe"),
                        ordering: Str(b"UCS"),
                        supplement: 0,
                    },
                );
                for (&glyph, &c) in used {
                    cmap.pair(glyph, c);
                }
                pdf.cmap(ids.to_unicode, &cmap.finish());
            }
        }
        Ok(())
    }
}

/// The object numbers of the font.
pub struct FontIds {
    pub font: Ref,
    descendant: Ref,
    descriptor: Ref,
    file: Ref,
    to_unicode: Ref,
}

impl FontIds {
    /// `font` is the one pages refer to; `next` gives the rest.
    pub fn new(font: Ref, mut next: impl FnMut() -> Ref) -> Self {
        let (descendant, descriptor, file, to_unicode) = (next(), next(), next(), next());
        Self {
            font,
            descendant,
            descriptor,
            file,
            to_unicode,
        }
    }

    pub fn of(&self, part: Part) -> Ref {
        match part {
            Part::Type0 => self.font,
            Part::Descendant => self.descendant,
            Part::Descriptor => self.descriptor,
            Part::File => self.file,
            Part::ToUnicode => self.to_unicode,
        }
    }
}

/// The objects of the font, in the order they are written.
#[derive(Clone, Copy)]
pub enum Part {
    Type0,
    Descendant,
    Descriptor,
    File,
    ToUnicode,
}

impl Part {
    pub const ALL: [Part; 5] = [
        Part::Type0,
        Part::Descendant,
        Part::Descriptor,
        Part::File,
        Part::ToUnicode,
    ];
}
