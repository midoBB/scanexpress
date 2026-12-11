//! Merging the two languages' lines, and Arabic in visual order (TRUTH.md
//! §15.4 step 6 and §15.5): ports of the script's `merge_lines`,
//! `iou`, `is_arabic` and `visual_order`. They match its behaviour on purpose, quirks included.

use std::cmp::Ordering;

use unicode_general_category::{GeneralCategory, get_general_category};

use super::Model;

/// A line of text and where it is on the page: left, top, right, bottom, in
/// pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    pub bbox: [f64; 4],
}

/// Python's `str.isalpha`: a letter of any case or kind (not a mark).
fn is_letter(c: char) -> bool {
    use GeneralCategory::*;
    matches!(
        get_general_category(c),
        UppercaseLetter | LowercaseLetter | TitlecaseLetter | ModifierLetter | OtherLetter
    )
}

/// Python's `str.isspace`, which also counts the separators U+001C to U+001F.
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// The script's ARABIC_RE: the Arabic, Arabic Supplement, Presentation Forms-A
/// and Presentation Forms-B blocks.
fn in_arabic_blocks(c: char) -> bool {
    matches!(c, '\u{600}'..='\u{6ff}' | '\u{750}'..='\u{77f}' | '\u{fb50}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

/// Mostly Arabic letters (the Arabic model also reads Latin, less well).
pub fn is_arabic(text: &str) -> bool {
    let letters = text.chars().filter(|&c| is_letter(c)).count();
    let arabic = text
        .chars()
        .filter(|&c| is_letter(c) && in_arabic_blocks(c))
        .count();
    letters > 0 && 2 * arabic >= letters
}

/// Intersection over union of two boxes (left, top, right, bottom).
pub fn iou(a: [f64; 4], b: [f64; 4]) -> f64 {
    let ix = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
    let iy = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let inter = ix * iy;
    let union = (a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - inter;
    if union != 0.0 { inter / union } else { 0.0 }
}

/// One line for each place the languages read, the first language's boxes
/// first. `per_language` is in order of preference. A line of a later
/// language that overlaps (IoU above 0.5) a merged line replaces it if it is
/// Arabic, and is dropped otherwise. One that overlaps none is added if it is
/// Arabic or not the Arabic model's. The result is ordered by
/// `round(top / 15)`, then left.
pub fn merge_lines(per_language: &[(Model, Vec<Line>)]) -> Vec<Line> {
    let Some(((_, first), later)) = per_language.split_first() else {
        return Vec::new();
    };
    let mut merged = first.clone();
    for (model, lines) in later {
        for line in lines {
            let mut best = None;
            let mut best_iou = 0.0;
            for (index, m) in merged.iter().enumerate() {
                let v = iou(m.bbox, line.bbox);
                if v > best_iou {
                    best = Some(index);
                    best_iou = v;
                }
            }
            let arabic = *model == Model::Arabic && is_arabic(&line.text);
            match best {
                Some(index) if best_iou > 0.5 => {
                    if arabic {
                        merged[index] = line.clone();
                    }
                }
                _ if arabic || *model != Model::Arabic => merged.push(line.clone()),
                _ => {}
            }
        }
    }
    // Python's round() goes to the even neighbour on a half; the sort is stable.
    merged.sort_by(|a, b| {
        let row = |l: &Line| (l.bbox[1] / 15.0).round_ties_even();
        row(a)
            .partial_cmp(&row(b))
            .and_then(|o| match o {
                Ordering::Equal => a.bbox[0].partial_cmp(&b.bbox[0]),
                o => Some(o),
            })
            .unwrap_or(Ordering::Equal)
    });
    merged
}

/// Glyphs are laid out left to right, so right-to-left text is written in
/// visual order; PDF readers then reorder it back to logical order.
///
/// Not the full bidirectional algorithm: the order of the runs and the letters
/// of Arabic runs are reversed, while numbers and Latin stay as they are, so
/// that a date such as `2025-11-19` is not split into three runs that readers
/// glue back together as `19-11-2025`.
pub fn visual_order(text: &str) -> String {
    if !text.chars().any(in_arabic_blocks) {
        return text.to_owned();
    }
    let parts = split_arabic_runs(text);
    let reversed = |p: &str| p.chars().rev().collect::<String>();
    let right_to_left = text
        .chars()
        .find(|&c| is_letter(c))
        .is_some_and(in_arabic_blocks);
    if !right_to_left {
        // A left-to-right line with some Arabic in it.
        return parts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                if i % 2 == 1 {
                    reversed(p)
                } else {
                    (*p).to_owned()
                }
            })
            .collect();
    }
    parts
        .iter()
        .enumerate()
        .rev()
        .map(|(i, p)| {
            if i % 2 == 1 {
                return reversed(p);
            }
            // Keep "2025-11-19" as it is, and move its spaces across.
            let core = p.trim_matches(is_space);
            if core.is_empty() {
                return (*p).to_owned();
            }
            let lead = &p[..p.len() - p.trim_start_matches(is_space).len()];
            let trail = &p[p.trim_end_matches(is_space).len()..];
            format!("{trail}{core}{lead}")
        })
        .collect()
}

/// `re.split` on the script's AR_RUN_RE, an Arabic run being Arabic characters
/// with whitespace between them: what is between the runs and the runs, in turn,
/// starting and ending with what is between (possibly nothing).
fn split_arabic_runs(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    loop {
        let Some(start) = rest.find(in_arabic_blocks) else {
            parts.push(rest);
            return parts;
        };
        let mut end = start;
        loop {
            let tail = &rest[end..];
            end += tail.len() - tail.trim_start_matches(in_arabic_blocks).len();
            // Whitespace goes with the run only if Arabic follows it.
            let after = &rest[end..];
            let gap = after.len() - after.trim_start_matches(is_space).len();
            if gap > 0 && after[gap..].starts_with(in_arabic_blocks) {
                end += gap;
            } else {
                break;
            }
        }
        parts.push(&rest[..start]);
        parts.push(&rest[start..end]);
        rest = &rest[end..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected values are those of the script's own functions (inbox_ocr.py),
    // run on the same inputs. The IoU and ordering cases are worked by hand.

    #[test]
    fn is_arabic_wants_half_the_letters_to_be_arabic() {
        for (text, expected) in [
            ("مرحبا بالعالم", true),
            ("Total: 25 دينار", true),
            ("Invoice 12 فاتورة رقم 7 end", false),
            ("ABC DEF", false),
            ("", false),
            ("  ", false),
            // Arabic-Indic digits are not letters.
            ("١٢٣", false),
            ("123 456", false),
            // Marks are not letters either: four letters, all Arabic.
            ("فَتْحَة 12", true),
            ("a ـ b", false),
        ] {
            assert_eq!(is_arabic(text), expected, "{text:?}");
        }
    }

    #[test]
    fn visual_order_matches_the_script() {
        let nb = " ";
        for (text, expected) in [
            ("مرحبا بالعالم", "ملاعلاب ابحرم".to_owned()),
            // Dates and numbers keep their digits and their order.
            (
                "تاريخ 2025-11-19 الوثيقة",
                "ةقيثولا 2025-11-19 خيرات".to_owned(),
            ),
            ("2025-11-19 تاريخ", "خيرات 2025-11-19".to_owned()),
            ("سلام  عليكم  2026", "2026  مكيلع  مالس".to_owned()),
            ("Total: 25 دينار", "Total: 25 رانيد".to_owned()),
            ("نص (12) آخر", "رخآ (12) صن".to_owned()),
            ("فَتْحَة 12", "12 ةَحْتَف".to_owned()),
            (" مرحبا ", " ابحرم ".to_owned()),
            // A Latin line with an Arabic run: only the run is turned.
            (
                "Invoice 12 فاتورة رقم 7 end",
                "Invoice 12 مقر ةروتاف 7 end".to_owned(),
            ),
            // No letter to say which way the line goes: left to right.
            ("١٢٣", "٣٢١".to_owned()),
            // No Arabic at all: untouched.
            ("ABC DEF", "ABC DEF".to_owned()),
            ("123 456", "123 456".to_owned()),
            ("", String::new()),
            ("  ", "  ".to_owned()),
            // A no-break space is whitespace, so it joins two Arabic words.
            (&format!("مدينة{nb}الخضراء x"), format!("x ءارضخلا{nb}ةنيدم")),
        ] {
            assert_eq!(visual_order(text), expected, "{text:?}");
        }
    }

    #[test]
    fn iou_is_intersection_over_union() {
        let a = [0.0, 0.0, 10.0, 10.0];
        for (b, expected) in [
            (a, 1.0),
            ([5.0, 5.0, 15.0, 15.0], 1.0 / 7.0),
            ([0.0, 0.0, 10.0, 5.0], 0.5),
            ([0.0, 0.0, 5.0, 10.0], 0.5),
            // Touching, apart and empty.
            ([10.0, 0.0, 20.0, 10.0], 0.0),
            ([20.0, 20.0, 30.0, 30.0], 0.0),
            ([0.0, 0.0, 0.0, 0.0], 0.0),
        ] {
            assert!((iou(a, b) - expected).abs() < 1e-15, "{b:?}");
        }
        assert!((iou([0.0, 0.0, 10.0, 5.0], [0.0, 0.0, 5.0, 10.0]) - 1.0 / 3.0).abs() < 1e-15);
        assert_eq!(iou([0.0; 4], [0.0; 4]), 0.0);
    }

    fn line(text: &str, bbox: [f64; 4]) -> Line {
        Line {
            text: text.to_owned(),
            bbox,
        }
    }

    fn merged(french: Vec<Line>, arabic: Vec<Line>) -> Vec<Line> {
        merge_lines(&[(Model::French, french), (Model::Arabic, arabic)])
    }

    #[test]
    fn an_arabic_reading_replaces_the_french_one_on_the_same_box() {
        let result = merged(
            vec![line("xx", [0.0, 0.0, 100.0, 20.0])],
            vec![line("مرحبا", [2.0, 0.0, 100.0, 20.0])],
        );
        assert_eq!(result, [line("مرحبا", [2.0, 0.0, 100.0, 20.0])]);
    }

    #[test]
    fn a_latin_reading_by_the_arabic_model_does_not_replace_french() {
        let result = merged(
            vec![line("Total 25", [0.0, 0.0, 100.0, 20.0])],
            vec![line("Total", [0.0, 0.0, 100.0, 20.0])],
        );
        assert_eq!(result, [line("Total 25", [0.0, 0.0, 100.0, 20.0])]);
    }

    #[test]
    fn arabic_lines_found_only_by_the_arabic_model_are_added() {
        let result = merged(
            vec![line("a", [0.0, 0.0, 100.0, 20.0])],
            vec![
                line("مرحبا", [0.0, 100.0, 100.0, 120.0]),
                line("abc", [0.0, 200.0, 100.0, 220.0]),
            ],
        );
        assert_eq!(
            result,
            [
                line("a", [0.0, 0.0, 100.0, 20.0]),
                line("مرحبا", [0.0, 100.0, 100.0, 120.0])
            ]
        );
    }

    #[test]
    fn an_arabic_line_overlapping_too_little_is_added_beside_the_french_one() {
        let result = merged(
            vec![line("a", [0.0, 0.0, 100.0, 20.0])],
            vec![line("مرحبا", [60.0, 0.0, 160.0, 20.0])],
        );
        assert_eq!(
            result,
            [
                line("a", [0.0, 0.0, 100.0, 20.0]),
                line("مرحبا", [60.0, 0.0, 160.0, 20.0])
            ]
        );
    }

    #[test]
    fn an_overlap_of_exactly_half_is_not_the_same_line() {
        let result = merged(
            vec![line("a", [0.0, 0.0, 10.0, 10.0])],
            vec![line("مرحبا", [0.0, 0.0, 10.0, 5.0])],
        );
        assert_eq!(
            result,
            [
                line("a", [0.0, 0.0, 10.0, 10.0]),
                line("مرحبا", [0.0, 0.0, 10.0, 5.0])
            ]
        );
    }

    #[test]
    fn the_first_of_equal_overlaps_is_the_one_replaced() {
        let result = merged(
            vec![
                line("a", [0.0, 0.0, 10.0, 10.0]),
                line("b", [0.0, 0.0, 10.0, 10.0]),
            ],
            vec![line("مرحبا", [0.0, 0.0, 10.0, 10.0])],
        );
        let texts: Vec<_> = result.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["مرحبا", "b"]);
    }

    #[test]
    fn lines_are_ordered_by_rounded_row_then_left_and_halves_go_to_even() {
        let result = merged(
            vec![
                line("c", [50.0, 30.0, 60.0, 40.0]),
                // Halves go to the even row: 7.5 / 15 = 0.5 is row 0, and 22.5 / 15 = 1.5
                // is row 2, with c, so d (left 0) comes before c (left 50).
                line("b", [0.0, 7.5, 10.0, 17.0]),
                line("a", [90.0, 0.0, 100.0, 10.0]),
                line("d", [0.0, 22.5, 10.0, 30.0]),
                line("e", [0.0, 52.5, 10.0, 60.0]),
            ],
            Vec::new(),
        );
        let texts: Vec<_> = result.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["b", "a", "d", "c", "e"]);
    }

    #[test]
    fn nothing_to_merge_is_nothing() {
        assert!(merge_lines(&[]).is_empty());
    }
}
