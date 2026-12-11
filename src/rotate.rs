//! Auto-rotation to upright (TRUTH.md §7).

use std::time::Instant;

use opencv::{
    core::{self, Mat, Point, Rect, Scalar, Size, Vector},
    dnn, imgproc,
    prelude::*,
};

/// PP-LCNet document orientation classifier (`models/README.md`).
const MODEL: &[u8] = include_bytes!("../models/doc_orientation.onnx");

/// Strokes at least this long (in pixels, at the size the axis is read at) are
/// form rules, not text.
const RULE: i32 = 40;

/// Under this confidence a page is left as scanned. The classifier tops out near
/// 0.93, and gives at least 0.89 on every fixture in every orientation.
const MIN_CONFIDENCE: f32 = 0.8;

/// The clockwise turn that brings a page upright.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rotation {
    None,
    Cw90,
    Half,
    Cw270,
}

/// Finds the turn that brings an 8-bit BGR page upright, and how sure that is,
/// from 0 to 1. A page it is not sure of gets [`Rotation::None`]: a wrong
/// rotation is worse than none.
///
/// The classifier names the turn, from two views of the page. Its answer counts
/// only if both name the same one and the direction of the text lines agrees on
/// which sides are the top and bottom. The confidence is then the surer view's
/// probability, and 0 otherwise.
pub fn detect(page: &Mat) -> opencv::Result<(Rotation, f32)> {
    if page.empty() || page.typ() != core::CV_8UC3 {
        return Err(opencv::Error::new(
            core::StsUnsupportedFormat,
            "rotation detection needs a non-empty 8-bit colour page",
        ));
    }
    let started = Instant::now();
    let axis = text_axis(page)?;
    let [cropped, squeezed] = classify(page)?;
    let guess = cropped.0;
    let confidence = if guess == squeezed.0 && axis == Some(Axis::of(guess)) {
        cropped.1.max(squeezed.1)
    } else {
        0.0
    };
    let sure = is_sure(confidence);
    let rotation = if sure { guess } else { Rotation::None };
    tracing::info!(
        ?rotation,
        confidence,
        ?cropped,
        ?squeezed,
        ?axis,
        elapsed = ?started.elapsed(),
        "rotate"
    );
    if !sure {
        tracing::warn!("orientation unsure, page left as scanned");
    }
    Ok((rotation, confidence))
}

/// Whether [`detect`] acts on a guess of this confidence.
pub fn is_sure(confidence: f32) -> bool {
    confidence >= MIN_CONFIDENCE
}

/// Which way the text lines of a page run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    /// The page is upright or upside down.
    Horizontal,
    /// The page lies on its side.
    Vertical,
}

impl Axis {
    /// The text lines of a page that needs `rotation`.
    fn of(rotation: Rotation) -> Self {
        match rotation {
            Rotation::None | Rotation::Half => Axis::Horizontal,
            Rotation::Cw90 | Rotation::Cw270 => Axis::Vertical,
        }
    }
}

/// Compares the row and column projection profiles of the print, tile by tile:
/// across text lines the profile swings between ink and gaps, along them it is
/// flat.
/// `None` when there is too little print or neither direction stands out.
fn text_axis(page: &Mat) -> opencv::Result<Option<Axis>> {
    /// Long side of the page the profiles are taken on.
    const SIDE: i32 = 1000;
    /// Part of each side ignored: shadows, torn edges, feed holes.
    const MARGIN: f64 = 0.05;
    /// A pixel is ink if it is this much darker than the mean of the square of
    /// this side around it.
    const NEIGHBOURHOOD: i32 = 31;
    const DARKER_BY: f64 = 15.0;
    /// A page with less ink than this has too little print to tell: the profiles
    /// of a few words and some rules are noise. Whole fixtures have 5% or more.
    const MIN_INK: f64 = 0.02;
    const MIN_RATIO: f64 = 1.5;

    let scale = f64::from(SIDE) / f64::from(page.cols().max(page.rows()));
    let mut small = Mat::default();
    imgproc::resize(
        page,
        &mut small,
        Size::default(),
        scale,
        scale,
        imgproc::INTER_AREA,
    )?;
    let mut grey = Mat::default();
    imgproc::cvt_color(&small, &mut grey, imgproc::COLOR_BGR2GRAY, 0)?;
    let margin = |side: i32| (f64::from(side) * MARGIN) as i32;
    let (x, y) = (margin(grey.cols()), margin(grey.rows()));
    let inner = Mat::roi(
        &grey,
        Rect::new(x, y, grey.cols() - 2 * x, grey.rows() - 2 * y),
    )?;

    // Ink is 255. A local threshold keeps coloured blocks from reading as ink.
    let mut ink = Mat::default();
    imgproc::adaptive_threshold(
        &inner,
        &mut ink,
        255.0,
        imgproc::ADAPTIVE_THRESH_MEAN_C,
        imgproc::THRESH_BINARY_INV,
        NEIGHBOURHOOD,
        DARKER_BY,
    )?;

    let mut text = ink.try_clone()?;
    for rule in [Size::new(RULE, 1), Size::new(1, RULE)] {
        let kernel =
            imgproc::get_structuring_element(imgproc::MORPH_RECT, rule, Point::new(-1, -1))?;
        let mut rules = Mat::default();
        imgproc::morphology_ex(
            &ink,
            &mut rules,
            imgproc::MORPH_OPEN,
            &kernel,
            Point::new(-1, -1),
            1,
            core::BORDER_CONSTANT,
            imgproc::morphology_default_border_value()?,
        )?;
        let mut rest = Mat::default();
        core::subtract(&text, &rules, &mut rest, &core::no_array(), -1)?;
        text = rest;
    }

    remove_long_strokes(&mut text)?;

    if core::mean(&text, &core::no_array())?[0] < MIN_INK * 255.0 {
        return Ok(None);
    }
    let (rows, columns) = tiled_variances(&text)?;
    Ok(if rows > MIN_RATIO * columns {
        Some(Axis::Horizontal)
    } else if columns > MIN_RATIO * rows {
        Some(Axis::Vertical)
    } else {
        None
    })
}

/// The summed variances of the row and column profiles of every tile of the
/// mask. Tile by tile, so that neither the layout of the page (a block of print
/// between blank margins) nor a slight tilt, which smears the lines across a
/// whole page but not across a tile, swamps the lines themselves. Partial tiles
/// at the right and bottom edges are left out.
fn tiled_variances(mask: &Mat) -> opencv::Result<(f64, f64)> {
    /// Side of the tiles the profiles are taken on.
    const TILE: i32 = 100;

    let (mut rows, mut columns) = (0.0, 0.0);
    for y in 0..mask.rows() / TILE {
        for x in 0..mask.cols() / TILE {
            let tile = Mat::roi(mask, Rect::new(x * TILE, y * TILE, TILE, TILE))?;
            rows += profile_variance(&tile, 1)?;
            columns += profile_variance(&tile, 0)?;
        }
    }
    Ok((rows, columns))
}

/// Clears the connected strokes that are long and thin in either direction:
/// form rules that bend or tilt, which the straight kernels above miss.
fn remove_long_strokes(ink: &mut Mat) -> opencv::Result<()> {
    /// Strokes whose longer side is at least [`RULE`] pixels and at least this
    /// many times their shorter side.
    const THIN: i32 = 8;

    let mut labels = Mat::default();
    let mut stats = Mat::default();
    let mut centroids = Mat::default();
    let count = imgproc::connected_components_with_stats(
        ink,
        &mut labels,
        &mut stats,
        &mut centroids,
        8,
        core::CV_32S,
    )?;
    let mut is_rule = vec![false; count as usize];
    for label in 1..count {
        let width = *stats.at_2d::<i32>(label, imgproc::CC_STAT_WIDTH)?;
        let height = *stats.at_2d::<i32>(label, imgproc::CC_STAT_HEIGHT)?;
        let (long, short) = (width.max(height), width.min(height));
        is_rule[label as usize] = long >= RULE && long >= THIN * short;
    }
    let labels = labels.data_typed::<i32>()?;
    for (pixel, &label) in ink.data_bytes_mut()?.iter_mut().zip(labels) {
        if is_rule[label as usize] {
            *pixel = 0;
        }
    }
    Ok(())
}

/// The variance of the page averaged into one column (`dim` 1) or row (0).
fn profile_variance(mask: &impl core::ToInputArray, dim: i32) -> opencv::Result<f64> {
    let mut profile = Mat::default();
    core::reduce(mask, &mut profile, dim, core::REDUCE_AVG, core::CV_32F)?;
    let mut mean = Mat::default();
    let mut deviation = Mat::default();
    core::mean_std_dev(&profile, &mut mean, &mut deviation, &core::no_array())?;
    Ok(deviation.at::<f64>(0)?.powi(2))
}

/// The classifier's likeliest turn for the page and its probability, from two
/// views of it: the centre crop it was trained on, and the whole page squeezed
/// to the same square, which keeps the header and footer. The crop alone is
/// unsure of some pages, and the squeezed page alone is at times sure of a
/// wrong answer (TRUTH.md §7).
fn classify(page: &Mat) -> opencv::Result<[(Rotation, f32); 2]> {
    /// Side of the model's square input.
    const INPUT: i32 = 224;
    /// Short side of the page the centre crop is cut from.
    const CROP_FROM: i32 = 256;

    let scale = f64::from(CROP_FROM) / f64::from(page.cols().min(page.rows()));
    let mut shrunk = Mat::default();
    imgproc::resize(
        page,
        &mut shrunk,
        Size::default(),
        scale,
        scale,
        imgproc::INTER_AREA,
    )?;
    let centre = Rect::new(
        (shrunk.cols() - INPUT) / 2,
        (shrunk.rows() - INPUT) / 2,
        INPUT,
        INPUT,
    );
    let cropped = Mat::roi(&shrunk, centre)?.try_clone()?;

    let mut squeezed = Mat::default();
    imgproc::resize(
        page,
        &mut squeezed,
        Size::new(INPUT, INPUT),
        0.0,
        0.0,
        imgproc::INTER_AREA,
    )?;

    let mut net = dnn::read_net_from_onnx_buffer(&Vector::from_slice(MODEL))?;
    Ok([
        classify_view(&mut net, &cropped)?,
        classify_view(&mut net, &squeezed)?,
    ])
}

/// Runs the model on one 224 × 224 BGR view.
fn classify_view(net: &mut dnn::Net, view: &Mat) -> opencv::Result<(Rotation, f32)> {
    /// The model's classes are the clockwise turn the page has had: 0, 90, 180
    /// and 270 degrees. These undo them.
    const UNDO: [Rotation; 4] = [
        Rotation::None,
        Rotation::Cw270,
        Rotation::Half,
        Rotation::Cw90,
    ];
    // The model was trained on RGB with the ImageNet statistics.
    const MEAN: [f64; 3] = [0.485, 0.456, 0.406];
    const STD: [f64; 3] = [0.229, 0.224, 0.225];

    let mut rgb = Mat::default();
    imgproc::cvt_color(view, &mut rgb, imgproc::COLOR_BGR2RGB, 0)?;
    let mut unit = Mat::default();
    rgb.convert_to(&mut unit, core::CV_32F, 1.0 / 255.0, 0.0)?;
    let mut centred = Mat::default();
    core::subtract(
        &unit,
        &Scalar::new(MEAN[0], MEAN[1], MEAN[2], 0.0),
        &mut centred,
        &core::no_array(),
        -1,
    )?;
    let mut input = Mat::default();
    core::divide2(
        &centred,
        &Scalar::new(STD[0], STD[1], STD[2], 0.0),
        &mut input,
        1.0,
        -1,
    )?;

    let blob = dnn::blob_from_image(
        &input,
        1.0,
        Size::default(),
        Scalar::default(),
        false,
        false,
        core::CV_32F,
    )?;
    net.set_input(&blob, "", 1.0, Scalar::default())?;
    let output = net.forward_single("")?;
    let scores = output.data_typed::<f32>()?;
    Ok(UNDO
        .into_iter()
        .zip(scores.iter().copied())
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .expect("four classes"))
}

/// Turns the page. Pixels are moved, never resampled.
pub fn apply(page: &Mat, rotation: Rotation) -> opencv::Result<Mat> {
    let code = match rotation {
        Rotation::None => return page.try_clone(),
        Rotation::Cw90 => core::ROTATE_90_CLOCKWISE,
        Rotation::Half => core::ROTATE_180,
        Rotation::Cw270 => core::ROTATE_90_COUNTERCLOCKWISE,
    };
    let mut out = Mat::default();
    core::rotate(page, &mut out, code)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path, time::Duration};

    use opencv::core::{Mat, Point, Scalar};

    use super::*;
    use crate::fixtures;

    const ALL: [Rotation; 4] = [
        Rotation::None,
        Rotation::Cw90,
        Rotation::Half,
        Rotation::Cw270,
    ];

    /// The turn that undoes `rotation`.
    fn inverse(rotation: Rotation) -> Rotation {
        match rotation {
            Rotation::Cw90 => Rotation::Cw270,
            Rotation::Cw270 => Rotation::Cw90,
            other => other,
        }
    }

    fn blank() -> Mat {
        Mat::new_rows_cols_with_default(1754, 1240, core::CV_8UC3, Scalar::all(255.0)).unwrap()
    }

    /// An upright A4 page of printed French at 150 dpi.
    fn printed_page() -> Mat {
        const LINES: [&str; 6] = [
            "Facture du mois de janvier pour le bureau",
            "Quantite et designation des produits livres",
            "Le paiement est attendu avant le quinze",
            "Merci de votre confiance et a bientot",
            "Total hors taxes, timbre fiscal compris",
            "Signature et cachet du responsable",
        ];
        let mut page = blank();
        for row in 0..30 {
            imgproc::put_text(
                &mut page,
                LINES[row % LINES.len()],
                Point::new(100, 150 + 50 * row as i32),
                imgproc::FONT_HERSHEY_COMPLEX,
                1.1,
                Scalar::all(0.0),
                2,
                imgproc::LINE_AA,
                false,
            )
            .unwrap();
        }
        page
    }

    #[test]
    fn a_printed_page_is_brought_upright_from_every_orientation() {
        let page = printed_page();

        for turn in ALL {
            let (rotation, confidence) = detect(&apply(&page, turn).unwrap()).unwrap();

            assert_eq!(rotation, inverse(turn), "turned {turn:?}, {confidence}");
            assert!(confidence >= MIN_CONFIDENCE);
        }
    }

    #[test]
    fn a_page_without_print_is_left_as_scanned() {
        // The back of a one-sided sheet, with a stain on it.
        let mut page = blank();
        imgproc::circle(
            &mut page,
            Point::new(300, 400),
            40,
            Scalar::all(90.0),
            -1,
            imgproc::LINE_AA,
            0,
        )
        .unwrap();

        assert_eq!(detect(&page).unwrap(), (Rotation::None, 0.0));
    }

    #[test]
    fn rejects_anything_but_8_bit_colour() {
        assert!(detect(&Mat::default()).is_err());
    }

    /// The `rotation = <degrees>` line of a fixture's `expected.toml`.
    fn expected_rotation(dir: &Path) -> Rotation {
        let text = fs::read_to_string(dir.join("expected.toml")).unwrap();
        let degrees = text
            .lines()
            .map(|line| line.split('#').next().unwrap_or_default().trim())
            .find_map(|line| line.strip_prefix("rotation"))
            .and_then(|rest| rest.trim().strip_prefix('='))
            .and_then(|value| value.trim().parse::<u32>().ok());
        match degrees {
            Some(0) => Rotation::None,
            Some(90) => Rotation::Cw90,
            Some(180) => Rotation::Half,
            Some(270) => Rotation::Cw270,
            _ => panic!("no valid rotation in {}", dir.display()),
        }
    }

    /// `expected.toml` gives the clockwise turn that brings `raw.png` upright.
    /// Run with `--nocapture` for the figures.
    #[test]
    fn every_fixture_is_brought_upright_from_every_orientation() {
        let dirs = fixtures::holding(&["raw.png", "expected.toml"]);
        if dirs.is_empty() {
            eprintln!("skipped: no fixtures in {}", fixtures::dir().display());
            return;
        }

        let _cores = fixtures::cores();
        let mut failures = Vec::new();
        for dir in dirs {
            let name = dir.file_name().unwrap().to_string_lossy().into_owned();
            let raw = fixtures::read(dir.join("raw.png"));
            let upright = apply(&raw, expected_rotation(&dir)).unwrap();
            // The four turns of the upright page include the scan itself.
            for turn in ALL {
                let page = apply(&upright, turn).unwrap();

                let started = Instant::now();
                let (rotation, confidence) = detect(&page).unwrap();
                let elapsed = started.elapsed();

                let figures =
                    format!("{name} turned {turn:?}: {rotation:?} {confidence:.3}, {elapsed:.0?}");
                eprintln!("{figures}");
                if rotation != inverse(turn) || elapsed >= Duration::from_millis(500) {
                    failures.push(figures);
                }
            }
        }
        assert!(failures.is_empty(), "wrong or slow: {failures:#?}");
    }

    /// Parts of a page stand in for documents with little to go by. Some may be
    /// left as scanned, but none may be turned the wrong way.
    #[test]
    fn no_part_of_a_fixture_is_turned_the_wrong_way() {
        let dirs = fixtures::holding(&["raw.png", "expected.toml"]);
        if dirs.is_empty() {
            eprintln!("skipped: no fixtures in {}", fixtures::dir().display());
            return;
        }

        let _cores = fixtures::cores();
        let mut failures = Vec::new();
        for dir in dirs {
            let name = dir.file_name().unwrap().to_string_lossy().into_owned();
            let upright = apply(
                &fixtures::read(dir.join("raw.png")),
                expected_rotation(&dir),
            )
            .unwrap();
            let (width, height) = (upright.cols(), upright.rows());
            // Halves side by side, then thirds and quarters on top of each other.
            for (across, down) in [(2, 1), (1, 3), (1, 4)] {
                for index in 0..across * down {
                    let part = Rect::new(
                        index % across * width / across,
                        index / across * height / down,
                        width / across,
                        height / down,
                    );
                    let part = Mat::roi(&upright, part).unwrap().try_clone().unwrap();
                    for turn in ALL {
                        let (rotation, _) = detect(&apply(&part, turn).unwrap()).unwrap();
                        if rotation != Rotation::None && rotation != inverse(turn) {
                            failures.push(format!(
                                "{name} {across}x{down} #{index} turned {turn:?}: {rotation:?}"
                            ));
                        }
                    }
                }
            }
        }
        assert!(failures.is_empty(), "turned the wrong way: {failures:#?}");
    }

    #[test]
    fn apply_turns_the_page_clockwise_without_touching_a_pixel() {
        // 1 2 3
        // 4 5 6
        let page = Mat::from_slice_2d(&[[1u8, 2, 3], [4, 5, 6]]).unwrap();
        let turned = |rotation| {
            let out = apply(&page, rotation).unwrap();
            (out.rows(), out.cols(), out.data_bytes().unwrap().to_vec())
        };

        assert_eq!(turned(Rotation::None), (2, 3, vec![1, 2, 3, 4, 5, 6]));
        assert_eq!(turned(Rotation::Cw90), (3, 2, vec![4, 1, 5, 2, 6, 3]));
        assert_eq!(turned(Rotation::Half), (2, 3, vec![6, 5, 4, 3, 2, 1]));
        assert_eq!(turned(Rotation::Cw270), (3, 2, vec![3, 6, 2, 5, 1, 4]));
    }
}
