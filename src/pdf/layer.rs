//! The invisible text layer (TRUTH.md §15.5, §16.2), shared by the writer
//! (the page is made here, so its upright space is its own) and the update of
//! an existing PDF (the page has its own boxes, rotation and unit).

use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use pdf_writer::{Content, Name, types::TextRenderingMode};

use super::{
    font::{Font, FontIds, Part},
    update::{Geometry, Overlay, Update},
};
use crate::ocr::Line;

/// §15.5: the font size as a fraction of the box height, and how far the
/// baseline sits above the box's bottom, as one.
const SIZE: f32 = 0.85;
const BASELINE: f32 = 0.15;

/// The font's resource name on an existing page. Not [font::NAME]: a page of
/// someone else's may already use that one.
const EXISTING_NAME: &str = "ScanExpressText";

/// Where the upright page sits in the page's own coordinates. The upright page
/// is what the OCR image shows: the crop box turned by "/Rotate" so that it
/// reads upright, in points (1/72 inch), origin bottom-left, y up.
pub struct Placement {
    /// Height of the upright page, in points.
    height: f32,
    /// Upright points to default user space units, as a PDF matrix.
    matrix: [f32; 6],
}

impl Placement {
    /// A page that is its own upright page: the one the writer makes.
    pub fn upright(height: f32) -> Self {
        Self {
            height,
            matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        }
    }

    /// An existing page: its crop box (which may be off the origin and given
    /// corners in either order), "/Rotate" (clockwise, a multiple of 90) and
    /// "/UserUnit" (points per user space unit).
    pub fn of(page: &Geometry) -> Result<Self> {
        let (left, bottom, width, height) = visible(page)?;
        // Upright (u, v) -> user space: x = a·u + c·v + e, y = b·u + d·v + f.
        // Turning the page clockwise by r takes its bottom-left corner to the
        // top-left (90), top-right (180) or bottom-right (270).
        let (a, b, c, d, e, f, upright_height) = match page.rotate {
            0 => (1.0, 0.0, 0.0, 1.0, left, bottom, height),
            90 => (0.0, 1.0, -1.0, 0.0, left + width, bottom, width),
            180 => (-1.0, 0.0, 0.0, -1.0, left + width, bottom + height, height),
            270 => (0.0, -1.0, 1.0, 0.0, left, bottom + height, width),
            other => anyhow::bail!("a page is rotated by {other}"),
        };
        let s = 1.0 / page.user_unit;
        Ok(Self {
            height: upright_height * page.user_unit,
            matrix: [a * s, b * s, c * s, d * s, e, f],
        })
    }

    /// Height of the upright page in points.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn height(&self) -> f32 {
        self.height
    }

    /// The text matrix of a run whose origin is at upright (u, v).
    fn text_matrix(&self, u: f32, v: f32) -> [f32; 6] {
        let [a, b, c, d, e, f] = self.matrix;
        [a, b, c, d, u * a + v * c + e, u * b + v * d + f]
    }
}

/// The crop box within the media box (corners given in either order): left,
/// bottom, width and height in user space units.
fn visible(page: &Geometry) -> Result<(f32, f32, f32, f32)> {
    let sorted = |[x0, y0, x1, y1]: [f32; 4]| [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
    let (media, crop) = (sorted(page.media_box), sorted(page.crop_box));
    let (left, bottom) = (crop[0].max(media[0]), crop[1].max(media[1]));
    let (right, top) = (crop[2].min(media[2]), crop[3].min(media[3]));
    let (width, height) = (right - left, top - bottom);
    ensure!(
        width > 0.0 && height > 0.0 && page.user_unit > 0.0,
        "a page has an empty crop box or a unit of 0"
    );
    Ok((left, bottom, width, height))
}

/// Width and height of the upright page, in points: what a render of it at
/// `dpi` is `dpi / 72` times as many pixels across.
pub fn upright_size(page: &Geometry) -> Result<[f32; 2]> {
    let (_, _, width, height) = visible(page)?;
    let (width, height) = match page.rotate {
        90 | 270 => (height, width),
        _ => (width, height),
    };
    Ok([width * page.user_unit, height * page.user_unit])
}

/// Adds `lines` to a page's content as invisible text (render mode 3): each
/// at `SIZE` × its box height, its baseline `BASELINE` × that height above the
/// box's bottom, squeezed or stretched to the box's width. Boxes are in the
/// pixels of the page's image, `unit` points to the pixel. Whether any was added.
pub fn text_layer(
    content: &mut Content,
    font: &Font,
    name: Name,
    used: &mut BTreeMap<u16, char>,
    lines: &[Line],
    place: &Placement,
    unit: f32,
) -> bool {
    let mut any = false;
    for line in lines {
        let [left, top, right, bottom] = line.bbox.map(|pixels| pixels as f32 * unit);
        let (box_width, box_height) = (right - left, bottom - top);
        let run = font.run(&line.text, used);
        let size = SIZE * box_height;
        let natural = run.width * size;
        if run.glyphs.is_empty() || !(box_width > 0.0 && natural > 0.0) {
            continue;
        }
        let baseline = place.height - bottom + BASELINE * box_height;
        content
            .begin_text()
            .set_text_rendering_mode(TextRenderingMode::Invisible)
            .set_font(name, size)
            .set_horizontal_scaling(box_width / natural * 100.0)
            .set_text_matrix(place.text_matrix(left, baseline))
            .show(pdf_writer::Str(&run.glyphs))
            .end_text();
        any = true;
    }
    any
}

/// Lays `pages` (one list of lines per page of `update`, boxes in pixels of
/// the page as rendered at `dpi`, upright) over the existing pages.
///
/// The old content is wrapped in `q … Q` and the new starts from a text state
/// set here, so whatever the page's own content leaves in the graphics state
/// (a transform, spacing, a rise) cannot move the text.
pub fn add(update: &mut Update, pages: &[Vec<Line>], dpi: u32) -> Result<()> {
    ensure!(
        pages.len() == update.pages().len(),
        "the text layer needs one list of lines per page"
    );
    ensure!(dpi > 0, "the resolution must not be 0 dpi");
    if pages.iter().all(Vec::is_empty) {
        return Ok(());
    }
    let font = Font::load()?;
    let mut used = BTreeMap::new();
    let unit = 72.0 / dpi as f32;
    let mut layers = Vec::new();
    for (index, lines) in pages.iter().enumerate() {
        let place = Placement::of(&update.pages()[index])?;
        let mut content = Content::new();
        content
            .save_state()
            .set_char_spacing(0.0)
            .set_word_spacing(0.0)
            .set_rise(0.0);
        if text_layer(
            &mut content,
            &font,
            Name(EXISTING_NAME.as_bytes()),
            &mut used,
            lines,
            &place,
            unit,
        ) {
            content.restore_state();
            layers.push((index, content.finish()));
        }
    }
    if layers.is_empty() {
        return Ok(());
    }
    let first = update.alloc();
    let ids = FontIds::new(first, || update.alloc());
    for part in Part::ALL {
        let id = ids.of(part);
        let mut result = Ok(());
        update.add(id, |chunk| {
            result = font.write_part(chunk, &ids, part, &used);
        })?;
        result?;
    }
    for (index, layer) in layers {
        let mut after = b"Q\n".to_vec();
        after.extend_from_slice(&layer);
        update.overlay(
            index,
            Overlay {
                before: b"q\n".to_vec(),
                after,
                fonts: vec![(EXISTING_NAME.to_string(), ids.font)],
            },
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    use jiff::Timestamp;
    use pdf_writer::{Finish, Pdf, Rect, Ref};

    use super::*;

    const DPI: u32 = 100;

    fn geometry(crop_box: [f32; 4], rotate: i32, user_unit: f32) -> Geometry {
        Geometry {
            media_box: [0.0, 0.0, 612.0, 792.0],
            crop_box,
            rotate,
            user_unit,
        }
    }

    /// Where the upright point (u, v) lands in default user space.
    fn land(page: &Geometry, u: f32, v: f32) -> [f32; 2] {
        let m = Placement::of(page).unwrap().text_matrix(u, v);
        // A unit step along the text's x axis, and along its y, are the
        // columns of the matrix; the origin is (e, f).
        [m[4], m[5]]
    }

    /// Worked by hand on a 200 x 100 crop box at (10, 20): its bottom-left
    /// corner (10, 20) is the upright origin at 0°; turned clockwise the
    /// corner goes to the top-left (90°), top-right (180°), bottom-right
    /// (270°) of the upright page.
    #[test]
    fn the_upright_origin_goes_where_the_turn_puts_it() {
        let crop = [10.0, 20.0, 210.0, 120.0];
        assert_eq!(land(&geometry(crop, 0, 1.0), 0.0, 0.0), [10.0, 20.0]);
        // 90°: upright page is 100 wide, 200 tall; its top-left is the
        // box's bottom-left, so the upright origin (bottom-left) is the
        // box's bottom-right.
        assert_eq!(land(&geometry(crop, 90, 1.0), 0.0, 0.0), [210.0, 20.0]);
        assert_eq!(land(&geometry(crop, 180, 1.0), 0.0, 0.0), [210.0, 120.0]);
        assert_eq!(land(&geometry(crop, 270, 1.0), 0.0, 0.0), [10.0, 120.0]);
        // The upright top-right corner (u = width, v = height).
        assert_eq!(land(&geometry(crop, 0, 1.0), 200.0, 100.0), [210.0, 120.0]);
        assert_eq!(land(&geometry(crop, 90, 1.0), 100.0, 200.0), [10.0, 120.0]);
        assert_eq!(land(&geometry(crop, 180, 1.0), 200.0, 100.0), [10.0, 20.0]);
        assert_eq!(land(&geometry(crop, 270, 1.0), 100.0, 200.0), [210.0, 20.0]);
    }

    #[test]
    fn a_user_unit_shrinks_the_points_into_user_space_units() {
        // Crop box 100 x 50 user units of 2 points: the upright page is
        // 200 x 100 points, and its far corner is the box's far corner.
        let page = geometry([0.0, 0.0, 100.0, 50.0], 0, 2.0);
        assert_eq!(Placement::of(&page).unwrap().height(), 100.0);
        assert_eq!(land(&page, 200.0, 100.0), [100.0, 50.0]);
        let turned = geometry([0.0, 0.0, 100.0, 50.0], 90, 2.0);
        assert_eq!(Placement::of(&turned).unwrap().height(), 200.0);
        assert_eq!(land(&turned, 100.0, 200.0), [0.0, 50.0]);
    }

    #[test]
    fn a_crop_box_sticking_out_of_the_media_box_is_cut_to_it() {
        // Media box 0..612 x 0..792; the crop box reaches past its left and top.
        let page = geometry([-50.0, 100.0, 300.0, 900.0], 0, 1.0);
        assert_eq!(land(&page, 0.0, 0.0), [0.0, 100.0]);
        assert_eq!(Placement::of(&page).unwrap().height(), 692.0);
    }

    #[test]
    fn a_crop_box_given_in_the_other_order_is_the_same_box() {
        let a = geometry([10.0, 20.0, 210.0, 120.0], 90, 1.0);
        let b = geometry([210.0, 120.0, 10.0, 20.0], 90, 1.0);
        assert_eq!(land(&a, 30.0, 40.0), land(&b, 30.0, 40.0));
        assert!(Placement::of(&geometry([0.0, 0.0, 0.0, 5.0], 0, 1.0)).is_err());
        assert!(Placement::of(&geometry([0.0, 0.0, 5.0, 5.0], 45, 1.0)).is_err());
    }

    /// One page (400 x 300 user units), printing "Alpha" and "Bravo" in
    /// Helvetica, with whatever the page's content leaves behind it.
    fn fixture(crop: Option<[f32; 4]>, rotate: i32, tail: &str) -> Vec<u8> {
        let (catalog, tree, page, font, stream) = (
            Ref::new(1),
            Ref::new(2),
            Ref::new(3),
            Ref::new(4),
            Ref::new(5),
        );
        let mut pdf = Pdf::new();
        pdf.catalog(catalog).pages(tree);
        pdf.pages(tree).kids([page]).count(1);
        let mut leaf = pdf.page(page);
        leaf.parent(tree)
            .media_box(Rect::new(0.0, 0.0, 400.0, 300.0))
            .contents(stream);
        if let Some([a, b, c, d]) = crop {
            leaf.crop_box(Rect::new(a, b, c, d));
        }
        if rotate != 0 {
            leaf.rotate(rotate);
        }
        leaf.resources().fonts().pair(Name(b"F1"), font);
        leaf.finish();
        pdf.type1_font(font).base_font(Name(b"Helvetica"));
        let content = format!(
            "BT /F1 24 Tf 60 180 Td (Alpha) Tj ET\nBT /F1 18 Tf 150 90 Td (Bravo) Tj ET\n{tail}"
        );
        pdf.stream(stream, content.as_bytes());
        pdf.finish()
    }

    type Words = Vec<(String, [f32; 4])>;

    /// "pdftotext -bbox -cropbox": each word and its box (x, y down, in points of the
    /// page as shown), or None when poppler is missing.
    fn words(bytes: &[u8]) -> Option<Words> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("in.pdf");
        fs::write(&path, bytes).unwrap();
        let out = match Command::new("pdftotext")
            .args(["-bbox", "-cropbox"])
            .arg(&path)
            .arg("-")
            .output()
        {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipped: pdftotext is not installed");
                return None;
            }
            out => out.unwrap(),
        };
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        Some(
            text.lines()
                .filter(|l| l.contains("<word "))
                .map(|l| {
                    let attribute = |name: &str| -> f32 {
                        let rest = l.split(&format!("{name}=\"")).nth(1).unwrap();
                        rest.split('"').next().unwrap().parse().unwrap()
                    };
                    let word = l.split('>').nth(1).unwrap().split('<').next().unwrap();
                    (
                        word.to_string(),
                        [
                            attribute("xMin"),
                            attribute("yMin"),
                            attribute("xMax"),
                            attribute("yMax"),
                        ],
                    )
                })
                .collect(),
        )
    }

    /// Lays a line over each printed word, in the pixels of the page shown at
    /// `DPI` (a box taken from poppler's own reading of the printed page),
    /// and returns the layer's words as poppler finds them.
    fn layered(input: &[u8], tail_words: &[(&str, &str)]) -> Option<(Words, Words)> {
        let printed = words(input)?;
        let pixels = |points: f32| f64::from(points * DPI as f32 / 72.0);
        let mut lines = Vec::new();
        for (printed_word, layer_text) in tail_words {
            let (_, [x0, y0, x1, y1]) = printed.iter().find(|(w, _)| w == printed_word).unwrap();
            lines.push(Line {
                text: layer_text.to_string(),
                bbox: [pixels(*x0), pixels(*y0), pixels(*x1), pixels(*y1)],
            });
        }
        let mut update = Update::open(input).unwrap();
        add(&mut update, &[lines], DPI).unwrap();
        let at: Timestamp = "2026-12-11T12:00:00Z".parse().unwrap();
        let output = update.finish("0.1.0", at).unwrap();
        assert!(output.starts_with(input));
        let all = words(&output)?;
        let layer = all
            .into_iter()
            .filter(|(w, _)| tail_words.iter().any(|(_, t)| t == w))
            .collect();
        Some((printed, layer))
    }

    /// The layer's word lies within a few points of the printed word's box.
    fn assert_over(printed: &Words, layer: &Words, pairs: &[(&str, &str)]) {
        assert_eq!(layer.len(), pairs.len(), "{layer:?}");
        for (printed_word, layer_text) in pairs {
            let (_, p) = printed.iter().find(|(w, _)| w == printed_word).unwrap();
            let (_, l) = layer.iter().find(|(w, _)| w == layer_text).unwrap();
            for (axis, (got, want)) in l.iter().zip(p).enumerate() {
                // The layer's box is the font's ascent to descent over 85 %
                // of the line's height, so its height is not the print's:
                // the horizontal edges are held to 2 pt, the vertical to 8.
                let slack = if axis % 2 == 0 { 2.0 } else { 8.0 };
                assert!(
                    (got - want).abs() < slack,
                    "{layer_text}: {l:?} against {printed_word}: {p:?}"
                );
            }
            // And overlaps: the centres are close.
            let centre = |b: &[f32; 4]| [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
            let (cp, cl) = (centre(p), centre(l));
            assert!(
                (cp[0] - cl[0]).abs() < 2.0 && (cp[1] - cl[1]).abs() < 6.0,
                "{l:?} {p:?}"
            );
        }
    }

    #[test]
    fn a_line_lands_on_its_printed_word_at_every_rotation() {
        let pairs = [("Alpha", "alpha"), ("Bravo", "bravo")];
        for rotate in [0, 90, 180, 270] {
            let Some((printed, layer)) = layered(&fixture(None, rotate, ""), &pairs) else {
                return;
            };
            assert_over(&printed, &layer, &pairs);
        }
    }

    #[test]
    fn a_line_lands_on_its_printed_word_with_a_crop_box_off_the_origin() {
        let pairs = [("Alpha", "alpha"), ("Bravo", "bravo")];
        for rotate in [0, 90, 180, 270] {
            let input = fixture(Some([30.0, 40.0, 380.0, 250.0]), rotate, "");
            let Some((printed, layer)) = layered(&input, &pairs) else {
                return;
            };
            assert_over(&printed, &layer, &pairs);
        }
    }

    #[test]
    fn the_transform_a_page_leaves_at_the_end_of_its_content_does_not_move_the_text() {
        let pairs = [("Alpha", "alpha")];
        // The page ends in a scale and a shift of its own, and text spacing,
        // none of it undone.
        let tail = "2 0 0 2 30 30 cm 5 Tc 9 Tw 7 Ts 50 Tz\n";
        let Some((printed, layer)) = layered(&fixture(None, 90, tail), &pairs) else {
            return;
        };
        assert_over(&printed, &layer, &pairs);
    }

    #[test]
    fn a_page_with_no_lines_gets_no_font_and_the_file_stays_a_prefix() {
        let input = fixture(None, 0, "");
        let mut update = Update::open(&input).unwrap();
        add(&mut update, &[vec![]], DPI).unwrap();
        let output = update.finish("0.1.0", "2026-12-11T12:00:00Z".parse().unwrap());
        assert!(output.unwrap().starts_with(&input));
    }

    #[test]
    fn lines_for_some_other_number_of_pages_are_refused() {
        let input = fixture(None, 0, "");
        let mut update = Update::open(&input).unwrap();
        assert!(add(&mut update, &[vec![], vec![]], DPI).is_err());
        assert!(add(&mut update, &[vec![]], 0).is_err());
    }
}
