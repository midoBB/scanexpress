//! Line recognition (TRUTH.md §15.4 steps 4–5).

use anyhow::{Result, ensure};
use opencv::{
    core::{self, Mat, Point, Point2f, Size, Vec3b, Vector},
    imgproc,
    prelude::*,
};

use super::{
    Model, Runtime,
    detect::{Quad, corners},
};

/// Every line is read at this height.
const HEIGHT: i32 = 48;

/// A line is at least this wide: narrower ones are padded to it.
const MIN_WIDTH: f64 = 320.0;

/// A line is at most this wide: wider ones are squeezed to it.
const MAX_WIDTH: i32 = 3200;

/// A crop at least this much taller than wide is a vertical line, turned.
const VERTICAL: f32 = 1.5;

/// Lines read together, as in PaddleX's OCR pipeline.
const BATCH: usize = 6;

/// Reads the lines of a page as one language.
pub struct Recognizer {
    model: Model,
    /// The characters of the model, in class order.
    dictionary: Vec<String>,
}

impl Recognizer {
    pub fn new(model: Model) -> Result<Self> {
        ensure!(
            matches!(model, Model::French | Model::Arabic),
            "{model:?} does not read text"
        );
        Ok(Self {
            model,
            dictionary: model.dictionary()?,
        })
    }

    pub fn model(&self) -> Model {
        self.model
    }

    /// What each box of an 8-bit BGR page says, in the same order. A box too
    /// thin to crop says nothing (an empty string), as PaddleX drops it. The
    /// Arabic model's lines come in reading order.
    ///
    /// The lines go through the model as PaddleX sends them: narrowest first,
    /// six at a time, each batch as wide as its widest line. A line's reading
    /// depends slightly on the width it is padded to.
    pub fn read(&self, runtime: &mut Runtime, page: &Mat, boxes: &[Quad]) -> Result<Vec<String>> {
        let mut lines = Vec::new();
        for (index, &quad) in boxes.iter().enumerate() {
            if let Some(line) = crop(page, quad)? {
                let ratio = f64::from(line.cols()) / f64::from(line.rows());
                lines.push((ratio, index, input(&line)?));
            }
        }
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut texts = vec![String::new(); boxes.len()];
        for batch in lines.chunks(BATCH) {
            let width = batch
                .iter()
                .map(|(_, _, line)| line.width)
                .max()
                .unwrap_or(0);
            let mut data = vec![0.0; batch.len() * 3 * HEIGHT as usize * width];
            for (n, (_, _, line)) in batch.iter().enumerate() {
                for row in 0..3 * HEIGHT as usize {
                    let (from, to) = (row * line.width, (n * 3 * HEIGHT as usize + row) * width);
                    data[to..to + line.width].copy_from_slice(&line.data[from..from + line.width]);
                }
            }
            let shape = [batch.len(), 3, HEIGHT as usize, width];
            let output = runtime.run(self.model, shape, data)?;
            let [n, steps, classes] = output.shape[..] else {
                anyhow::bail!(
                    "the {:?} model gave a tensor of shape {:?}",
                    self.model,
                    output.shape
                );
            };
            ensure!(
                n == batch.len(),
                "the {:?} model read {n} lines of {}",
                self.model,
                batch.len()
            );
            for ((_, index, _), scores) in
                batch.iter().zip(output.data.chunks_exact(steps * classes))
            {
                let visual = ctc(scores, steps, classes, &self.dictionary)?;
                texts[*index] = match self.model {
                    Model::Arabic => reading_order(&visual),
                    _ => visual,
                };
            }
        }
        Ok(texts)
    }
}

/// The line a box holds, upright: its minimum-area rectangle warped to a
/// rectangle (PaddleX's `get_minarea_rect_crop`), and turned a quarter
/// anticlockwise if it is much taller than wide. `None` if it has no area.
fn crop(page: &Mat, quad: Quad) -> opencv::Result<Option<Mat>> {
    let points: Vector<Point> = quad.into_iter().collect();
    let corners = corners(imgproc::min_area_rect(&points)?)?;

    // Float32 throughout, and truncated, as in PaddleX.
    let length = |a: Point2f, b: Point2f| {
        let (dx, dy) = (a.x - b.x, a.y - b.y);
        (dx * dx + dy * dy).sqrt()
    };
    let width = length(corners[0], corners[1]).max(length(corners[2], corners[3])) as i32;
    let height = length(corners[0], corners[3]).max(length(corners[1], corners[2])) as i32;
    if width <= 0 || height <= 0 {
        return Ok(None);
    }

    let (w, h) = (width as f32, height as f32);
    let upright: Vector<Point2f> = [
        Point2f::new(0.0, 0.0),
        Point2f::new(w, 0.0),
        Point2f::new(w, h),
        Point2f::new(0.0, h),
    ]
    .into_iter()
    .collect();
    let transform = imgproc::get_perspective_transform(
        &Vector::<Point2f>::from_iter(corners),
        &upright,
        core::DECOMP_LU,
    )?;
    let mut line = Mat::default();
    imgproc::warp_perspective(
        page,
        &mut line,
        &transform,
        Size::new(width, height),
        imgproc::INTER_CUBIC,
        core::BORDER_REPLICATE,
        core::Scalar::default(),
    )?;
    if h / w >= VERTICAL {
        let mut turned = Mat::default();
        core::rotate(&line, &mut turned, core::ROTATE_90_COUNTERCLOCKWISE)?;
        return Ok(Some(turned));
    }
    Ok(Some(line))
}

/// A line ready for the model: BGR planes (the models' `img_mode`) from -1 to 1, 48 high, `width`
/// wide (320 at least), the line itself at the left and zeros after it.
struct Input {
    width: usize,
    data: Vec<f32>,
}

fn input(line: &Mat) -> opencv::Result<Input> {
    let ratio = f64::from(line.cols()) / f64::from(line.rows());
    let height = f64::from(HEIGHT);
    let padded = (height * ratio.max(MIN_WIDTH / height)) as i32;
    let (padded, width) = if padded > MAX_WIDTH {
        (MAX_WIDTH, MAX_WIDTH)
    } else {
        (padded, ((height * ratio).ceil() as i32).min(padded))
    };

    let mut resized = Mat::default();
    imgproc::resize(
        line,
        &mut resized,
        Size::new(width, HEIGHT),
        0.0,
        0.0,
        imgproc::INTER_LINEAR,
    )?;
    let pixels = resized.data_typed::<Vec3b>()?;
    let (padded, width) = (padded as usize, width as usize);
    let mut data = vec![0.0; 3 * HEIGHT as usize * padded];
    let plane = HEIGHT as usize * padded;
    for (n, pixel) in pixels.iter().enumerate() {
        let (row, column) = (n / width, n % width);
        for (channel, &value) in pixel.iter().enumerate() {
            data[channel * plane + row * padded + column] = (f32::from(value) / 255.0 - 0.5) / 0.5;
        }
    }
    Ok(Input {
        width: padded,
        data,
    })
}

/// Greedy CTC decoding of `steps` rows of `classes` scores. A row's class is
/// its highest score; repeats of one class are one character, and the blank
/// (class 0) is none. Class `n` in 1..=len is `dictionary[n - 1]`; the last
/// class is the space.
fn ctc(scores: &[f32], steps: usize, classes: usize, dictionary: &[String]) -> Result<String> {
    ensure!(
        classes == dictionary.len() + 2 && scores.len() == steps * classes,
        "{} scores in {steps} steps of {classes} classes do not fit a dictionary of {}",
        scores.len(),
        dictionary.len()
    );
    let mut text = String::new();
    let mut previous = 0;
    for row in scores.chunks_exact(classes) {
        let (best, _) =
            row.iter()
                .enumerate()
                .fold((0, f32::NEG_INFINITY), |top, (class, &score)| {
                    if score > top.1 { (class, score) } else { top }
                });
        if best != previous && best != 0 {
            match dictionary.get(best - 1) {
                Some(character) => text.push_str(character),
                None => text.push(' '),
            }
        }
        previous = best;
    }
    Ok(text)
}

/// The Arabic model writes a line in visual order, left to right on the page;
/// PaddleX gives it back in reading order with python-bidi's `get_display`:
/// the Unicode bidirectional algorithm's reordering, base direction from the
/// first strong letter, and mirrored brackets in right-to-left runs.
fn reading_order(visual: &str) -> String {
    use unicode_bidi::BidiInfo;
    let info = BidiInfo::new(visual, None);
    let mut text = String::new();
    for paragraph in &info.paragraphs {
        let (levels, runs) = info.visual_runs(paragraph, paragraph.range.clone());
        for run in runs {
            let part = &visual[run.clone()];
            if levels[run.start].is_rtl() {
                text.extend(part.chars().rev().map(mirror));
            } else {
                text.push_str(part);
            }
        }
    }
    text
}

/// The character drawn for `c` in a right-to-left run, if it has a mirror
/// (Bidi_Mirroring_Glyph). Only the ones the Arabic dictionary holds.
fn mirror(c: char) -> char {
    const PAIRS: [(char, char); 10] = [
        ('(', ')'),
        ('<', '>'),
        ('[', ']'),
        ('{', '}'),
        ('«', '»'),
        ('‹', '›'),
        ('∋', '∈'),
        ('≤', '≥'),
        ('⊂', '⊃'),
        ('﹥', '﹤'),
    ];
    PAIRS
        .iter()
        .find_map(|&(a, b)| match c {
            _ if c == a => Some(b),
            _ if c == b => Some(a),
            _ => None,
        })
        .unwrap_or(match c {
            '∕' => '⧵',
            '∼' => '∽',
            _ => c,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    /// Scores that make each step's class the one given: a one-hot row.
    fn scores(classes: usize, steps: &[usize]) -> Vec<f32> {
        steps
            .iter()
            .flat_map(|&best| (0..classes).map(move |class| f32::from(class == best)))
            .collect()
    }

    fn dictionary() -> Vec<String> {
        ["a", "b", "é"].map(String::from).to_vec()
    }

    fn decode(steps: &[usize]) -> String {
        ctc(&scores(5, steps), steps.len(), 5, &dictionary()).unwrap()
    }

    #[test]
    fn classes_are_the_blank_the_dictionary_then_the_space() {
        // 0 is the blank, 1 to 3 the dictionary, 4 the space.
        assert_eq!(decode(&[1, 2, 3, 4, 1]), "abé a");
    }

    #[test]
    fn a_repeated_class_is_one_character() {
        assert_eq!(decode(&[1, 1, 1, 2, 2]), "ab");
    }

    #[test]
    fn a_blank_between_repeats_makes_two_characters() {
        assert_eq!(decode(&[1, 0, 1, 1, 0, 0, 1]), "aaa");
    }

    #[test]
    fn blanks_alone_say_nothing() {
        assert_eq!(decode(&[0, 0, 0]), "");
        assert_eq!(decode(&[]), "");
    }

    #[test]
    fn a_repeated_space_is_one_space() {
        assert_eq!(decode(&[1, 4, 4, 4, 2]), "a b");
    }

    #[test]
    fn scores_that_do_not_fit_the_dictionary_are_an_error() {
        assert!(ctc(&scores(6, &[1]), 1, 6, &dictionary()).is_err());
        assert!(ctc(&scores(5, &[1]), 2, 5, &dictionary()).is_err());
    }

    /// `rec_*` hold PaddleOCR's reading of `det_boxes.txt`
    /// (`scripts/make-recognition-ref.py`).
    fn references() -> Vec<std::path::PathBuf> {
        fixtures::holding(&[
            "det_input.png",
            "det_boxes.txt",
            "rec_crops.txt",
            "rec_fr.txt",
            "rec_ar.txt",
        ])
    }

    fn read_boxes(path: &std::path::Path) -> Vec<Quad> {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| {
                let v: Vec<i32> = line.split(' ').map(|v| v.parse().unwrap()).collect();
                std::array::from_fn(|i| Point::new(v[2 * i], v[2 * i + 1]))
            })
            .collect()
    }

    #[test]
    fn the_crops_are_paddleocrs() {
        let dirs = references();
        if dirs.is_empty() {
            eprintln!("skipped: no references in {}", fixtures::dir().display());
            return;
        }
        let mut problems = Vec::new();
        for dir in dirs {
            let page = fixtures::read(dir.join("det_input.png"));
            let boxes = read_boxes(&dir.join("det_boxes.txt"));
            let sizes = std::fs::read_to_string(dir.join("rec_crops.txt")).unwrap();
            assert_eq!(sizes.lines().count(), boxes.len());
            let (mut worst, mut count) = (0.0_f64, 0);
            for (i, (quad, size)) in boxes.iter().zip(sizes.lines()).enumerate() {
                let found = crop(&page, *quad).unwrap();
                let Some(found) = found else {
                    assert_eq!(size, "0 0", "{}: box {i}", dir.display());
                    continue;
                };
                let expected = fixtures::read(dir.join(format!("rec_crop_{i:03}.png")));
                if found.size().unwrap() != expected.size().unwrap() {
                    problems.push(format!(
                        "{}: crop {i} is {:?}, not {:?}",
                        dir.display(),
                        found.size().unwrap(),
                        expected.size().unwrap()
                    ));
                    continue;
                }
                let mut difference = Mat::default();
                core::absdiff(&found, &expected, &mut difference).unwrap();
                worst = worst.max(core::mean_def(&difference).unwrap()[0]);
                count += 1;
            }
            eprintln!(
                "{}: {count} crops, worst mean difference {worst:.4} levels",
                dir.display()
            );
            if worst > 0.0 {
                problems.push(format!("{}: crops differ by {worst} levels", dir.display()));
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }

    #[test]
    fn the_lines_read_as_paddleocr_reads_them() {
        let dirs = references();
        if dirs.is_empty() {
            eprintln!("skipped: no references in {}", fixtures::dir().display());
            return;
        }
        let _cores = fixtures::cores();
        let mut runtime = Runtime::default();
        let (mut total, mut same) = (0, 0);
        for dir in dirs {
            let page = fixtures::read(dir.join("det_input.png"));
            let boxes = read_boxes(&dir.join("det_boxes.txt"));
            for (model, file) in [(Model::French, "rec_fr.txt"), (Model::Arabic, "rec_ar.txt")] {
                let expected = std::fs::read_to_string(dir.join(file)).unwrap();
                let found = Recognizer::new(model)
                    .unwrap()
                    .read(&mut runtime, &page, &boxes)
                    .unwrap();
                assert_eq!(found.len(), expected.lines().count());
                for (i, (ours, theirs)) in found.iter().zip(expected.lines()).enumerate() {
                    total += 1;
                    if ours == theirs {
                        same += 1;
                    } else {
                        eprintln!(
                            "DIFF {} {model:?} box {i}:\n  ours   {ours:?}\n  theirs {theirs:?}",
                            dir.file_name().unwrap().to_string_lossy()
                        );
                    }
                }
            }
        }
        eprintln!("{same} of {total} lines are the same");
        // Every line, with the Arabic model's included. (With the crop fed as
        // RGB instead of BGR a fifth of them differed.)
        assert_eq!(same, total, "{same} of {total} lines are the same");
    }

    /// Expected values are python-bidi 0.6.12's `bidi.algorithm.get_display`,
    /// which PaddleX calls.
    #[test]
    fn arabic_comes_out_in_reading_order_as_python_bidi_gives_it() {
        for (visual, reading) in [
            ("مرحبا بالعالم", "ملاعلاب ابحرم"),
            ("صفحة 2026 4512", "4512 2026 ةحفص"),
            // Numbers keep their digits' order, but a date's parts turn round.
            ("تاريخ 2025-11-19 الوثيقة", "ةقيثولا 19-11-2025 خيرات"),
            ("Total: 25 دينار", "Total: 25 رانيد"),
            ("ABC DEF", "ABC DEF"),
            ("", ""),
        ] {
            assert_eq!(reading_order(visual), reading, "{visual}");
        }
    }

    #[test]
    fn brackets_in_right_to_left_runs_are_mirrored() {
        for (visual, reading) in [
            ("(3)) السطر", "رطسلا ((3)"),
            ("فاتورة (رقم 12)", "(12 مقر) ةروتاف"),
            ("شكرا [ok] «نعم»", "«معن» [ok] اركش"),
        ] {
            assert_eq!(reading_order(visual), reading, "{visual}");
        }
    }
}
