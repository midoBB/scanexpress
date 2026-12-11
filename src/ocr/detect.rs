//! Text detection (TRUTH.md §15.4 steps 1–3).

use anyhow::Result;
use opencv::{
    core::{
        self, Mat, Point, Point2f, Rect, RotatedRect, Scalar, Size, Size2f, ToInputArray, Vec3b,
        Vector,
    },
    imgproc,
    prelude::*,
};

use super::{Model, Runtime};

/// Pages are read at no more than this resolution.
const DPI: u32 = 200;

/// A pixel of the map is text above this probability.
const THRESHOLD: f64 = 0.3;

/// A region is text if the map averages at least this within its rectangle.
const BOX_THRESHOLD: f64 = 0.6;

/// How far a box grows from the text region the model marks: its area times
/// this, over its perimeter.
const UNCLIP_RATIO: f32 = 1.5;

/// A region narrower than this, in map pixels, is noise.
const MIN_REGION_SIDE: f32 = 3.0;

/// So is a box narrower than this once unclipped.
const MIN_BOX_SIDE: f32 = 5.0;

/// Regions past this many are ignored.
const MAX_REGIONS: usize = 3000;

/// A line of text on a page: its top left, top right, bottom right and bottom
/// left corners, in that page's pixels.
pub type Quad = [Point; 4];

/// The page as it is read: an 8-bit BGR page scanned at `dpi`, brought down to
/// [`DPI`]. One scanned at no more than that is left as it is.
pub fn downscale(page: &Mat, dpi: u32) -> opencv::Result<Mat> {
    if dpi <= DPI {
        return page.try_clone();
    }
    let factor = f64::from(DPI) / f64::from(dpi);
    let mut out = Mat::default();
    imgproc::resize(
        page,
        &mut out,
        Size::default(),
        factor,
        factor,
        imgproc::INTER_AREA,
    )?;
    Ok(out)
}

/// The lines of text on an 8-bit BGR page, as [`downscale`] gives it.
pub fn detect(runtime: &mut Runtime, page: &Mat) -> Result<Vec<Quad>> {
    let (shape, data) = input(page)?;
    let output = runtime.run(Model::Detection, shape, data)?;
    // One probability per input pixel.
    let [_, _, height, width] = shape;
    anyhow::ensure!(
        output.shape == [1, 1, height, width],
        "the detection model gave a map of shape {:?} for an input of {width}×{height}",
        output.shape
    );
    let map = Mat::new_rows_cols_with_data(height as i32, width as i32, &output.data)?;
    Ok(boxes(&map, page.size()?)?)
}

/// The detection model's input for an 8-bit BGR page, and its shape: the page
/// resized and normalised as PaddleX does, one plane per channel.
fn input(page: &Mat) -> opencv::Result<([usize; 4], Vec<f32>)> {
    /// The shortest side is brought up to this.
    const MIN_INPUT_SIDE: f64 = 64.0;
    /// The longest side is brought down to this.
    const MAX_INPUT_SIDE: f64 = 4000.0;
    /// The model's sides are multiples of this.
    const STRIDE: f64 = 32.0;
    // The ImageNet statistics, applied in this order to blue, green and red.
    const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
    const STD: [f32; 3] = [0.229, 0.224, 0.225];

    // The sides are truncated after each scaling and rounded to a multiple of
    // the stride with halves to even, as in PaddleX.
    let mut sides = [f64::from(page.cols()), f64::from(page.rows())];
    let up = MIN_INPUT_SIDE / sides[0].min(sides[1]);
    if up > 1.0 {
        sides = sides.map(|side| (side * up).trunc());
    }
    let down = MAX_INPUT_SIDE / sides[0].max(sides[1]);
    if down < 1.0 {
        sides = sides.map(|side| (side * down).trunc());
    }
    let [width, height] =
        sides.map(|side| ((side / STRIDE).round_ties_even() * STRIDE).max(STRIDE) as i32);

    let mut resized = Mat::default();
    imgproc::resize(
        page,
        &mut resized,
        Size::new(width, height),
        0.0,
        0.0,
        imgproc::INTER_LINEAR,
    )?;
    let pixels = resized.data_typed::<Vec3b>()?;
    let mut data = Vec::with_capacity(3 * pixels.len());
    for channel in 0..3 {
        let (mean, std) = (MEAN[channel], STD[channel]);
        data.extend(
            pixels
                .iter()
                .map(|pixel| (f32::from(pixel[channel]) / 255.0 - mean) / std),
        );
    }
    Ok(([1, 3, height as usize, width as usize], data))
}

/// The boxes in a probability map (one 32-bit float per pixel, how likely it is
/// to be text), scaled to a page of size `page`.
fn boxes(map: &(impl MatTraitConst + ToInputArray), page: Size) -> opencv::Result<Vec<Quad>> {
    let mut text = Mat::default();
    core::compare(map, &Scalar::all(THRESHOLD), &mut text, core::CMP_GT)?;
    let mut contours = Vector::<Vector<Point>>::new();
    imgproc::find_contours(
        &text,
        &mut contours,
        imgproc::RETR_LIST,
        imgproc::CHAIN_APPROX_SIMPLE,
        Point::new(0, 0),
    )?;

    let mut found = Vec::new();
    for contour in contours.iter().take(MAX_REGIONS) {
        let rect = imgproc::min_area_rect(&contour)?;
        if short_side(rect) < MIN_REGION_SIDE || score(map, corners(rect)?)? < BOX_THRESHOLD {
            continue;
        }
        let grown = unclip(rect);
        if short_side(grown) < MIN_BOX_SIDE {
            continue;
        }
        found.push(corners(grown)?.map(|corner| {
            Point::new(
                scale(corner.x, map.cols(), page.width),
                scale(corner.y, map.rows(), page.height),
            )
        }));
    }
    Ok(found)
}

/// Takes a coordinate from the map to the page, rounding halves to even as
/// PaddleX does.
fn scale(value: f32, map_side: i32, page_side: i32) -> i32 {
    let scaled = f64::from(value) * f64::from(page_side) / f64::from(map_side);
    (scaled.round_ties_even() as i32).clamp(0, page_side)
}

fn short_side(rect: RotatedRect) -> f32 {
    rect.size.width.min(rect.size.height)
}

/// The mean of the map inside a quadrilateral (PaddleX's "fast" score).
fn score(map: &impl MatTraitConst, quad: [Point2f; 4]) -> opencv::Result<f64> {
    let span = |values: [f32; 4], size: i32| {
        let low = values.into_iter().fold(f32::INFINITY, f32::min);
        let high = values.into_iter().fold(f32::NEG_INFINITY, f32::max);
        let clamp = |value: f32| (value as i32).clamp(0, size - 1);
        (clamp(low.floor()), clamp(high.ceil()))
    };
    let (left, right) = span(quad.map(|corner| corner.x), map.cols());
    let (top, bottom) = span(quad.map(|corner| corner.y), map.rows());
    let around = Rect::new(left, top, right - left + 1, bottom - top + 1);

    let mut mask = Mat::new_size_with_default(around.size(), core::CV_8UC1, Scalar::all(0.0))?;
    // PaddleX truncates the corners, it does not round them.
    let polygon: Vector<Point> = quad
        .iter()
        .map(|corner| {
            Point::new(
                (corner.x - left as f32) as i32,
                (corner.y - top as f32) as i32,
            )
        })
        .collect();
    imgproc::fill_poly_def(
        &mut mask,
        &Vector::<Vector<Point>>::from_iter([polygon]),
        Scalar::all(1.0),
    )?;
    Ok(core::mean(&Mat::roi(map, around)?, &mask)?[0])
}

/// Grows a rectangle by `area × UNCLIP_RATIO / perimeter` on each side.
fn unclip(rect: RotatedRect) -> RotatedRect {
    let Size2f { width, height } = rect.size;
    let distance = width * height * UNCLIP_RATIO / (2.0 * (width + height));
    RotatedRect {
        size: Size2f::new(width + 2.0 * distance, height + 2.0 * distance),
        ..rect
    }
}

/// The corners of a rectangle, in the order of [`Quad`].
pub(super) fn corners(rect: RotatedRect) -> opencv::Result<[Point2f; 4]> {
    let mut points = [Point2f::default(); 4];
    rect.points(&mut points)?;
    // PaddleX's order: of the two leftmost, the upper one is the top left and
    // the other the bottom left; likewise on the right.
    points.sort_by(|a, b| a.x.total_cmp(&b.x));
    let [a, b, c, d] = points;
    let (top_left, bottom_left) = if b.y > a.y { (a, b) } else { (b, a) };
    let (top_right, bottom_right) = if d.y > c.y { (c, d) } else { (d, c) };
    Ok([top_left, top_right, bottom_right, bottom_left])
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use opencv::{
        core::{self, Rect, Scalar},
        imgproc,
    };

    use super::*;
    use crate::{
        fixtures,
        rotate::{self, Rotation},
    };

    const MAP: Size = Size::new(640, 320);

    /// A map that is zero but for the given blocks of pixels.
    fn map(blocks: &[(Rect, f64)]) -> Mat {
        let mut map = Mat::new_size_with_default(MAP, core::CV_32FC1, Scalar::all(0.0)).unwrap();
        for &(block, probability) in blocks {
            imgproc::rectangle(
                &mut map,
                block,
                Scalar::all(probability),
                imgproc::FILLED,
                imgproc::LINE_8,
                0,
            )
            .unwrap();
        }
        map
    }

    /// The area two boxes share, over the area they cover together.
    fn iou(a: Quad, b: Quad) -> f64 {
        let polygon = |quad: Quad| -> Vector<Point2f> {
            quad.iter().map(|p| p.to::<f32>().unwrap()).collect()
        };
        let (a, b) = (polygon(a), polygon(b));
        let mut common = Vector::<Point2f>::new();
        let shared = imgproc::intersect_convex_convex(&a, &b, &mut common, true).unwrap();
        let area = |polygon| imgproc::contour_area(polygon, false).unwrap();
        f64::from(shared) / (area(&a) + area(&b) - f64::from(shared))
    }

    /// One box per line: "x y" for each of its four corners.
    fn read_boxes(path: &Path) -> Vec<Quad> {
        let text = fs::read_to_string(path).unwrap();
        text.lines()
            .map(|line| {
                let values: Vec<i32> = line.split(' ').map(|v| v.parse().unwrap()).collect();
                let values: [i32; 8] = values.try_into().expect("four corners");
                std::array::from_fn(|i| Point::new(values[2 * i], values[2 * i + 1]))
            })
            .collect()
    }

    /// `det_boxes.txt` holds PaddleOCR's boxes for `det_input.png`
    /// (`scripts/make-detection-ref.py`). Run with `--nocapture` for the figures.
    #[test]
    fn the_boxes_on_every_fixture_are_paddleocrs() {
        let dirs = fixtures::holding(&["det_input.png", "det_boxes.txt"]);
        if dirs.is_empty() {
            eprintln!("skipped: no references in {}", fixtures::dir().display());
            return;
        }

        let _cores = fixtures::cores();
        let mut runtime = Runtime::default();
        let mut failures = Vec::new();
        for dir in dirs {
            let name = dir.file_name().unwrap().to_string_lossy().into_owned();
            let page = fixtures::read(dir.join("det_input.png"));
            let expected = read_boxes(&dir.join("det_boxes.txt"));

            let found = detect(&mut runtime, &page).unwrap();

            // How many of `boxes` have a match among `others`.
            let matched = |boxes: &[Quad], others: &[Quad]| {
                let close = |a: &&Quad| others.iter().any(|&b| iou(**a, b) > 0.8);
                boxes.iter().filter(close).count()
            };
            let (theirs, ours) = (matched(&expected, &found), matched(&found, &expected));
            let worst = expected
                .iter()
                .map(|&a| found.iter().map(|&b| iou(a, b)).fold(0.0, f64::max))
                .fold(1.0, f64::min);
            let figures = format!(
                "{name}: {theirs}/{} of PaddleOCR's matched, {ours}/{} of ours, worst IoU {worst:.3}",
                expected.len(),
                found.len()
            );
            eprintln!("{figures}");
            if 100 * theirs < 95 * expected.len() || 100 * ours < 95 * found.len() {
                failures.push(figures);
            }
        }
        assert!(failures.is_empty(), "boxes differ: {failures:#?}");
    }

    /// The references must be what [`downscale`] makes of the fixture, one way
    /// up or another.
    #[test]
    fn the_references_were_made_from_pages_as_downscale_gives_them() {
        let dirs = fixtures::holding(&["v2_ref.png", "det_input.png"]);
        if dirs.is_empty() {
            eprintln!("skipped: no references in {}", fixtures::dir().display());
            return;
        }

        for dir in dirs {
            let page = fixtures::read(dir.join("v2_ref.png"));
            let expected = fixtures::read(dir.join("det_input.png"));

            // The fixtures are 300 dpi scans.
            let found = [
                Rotation::None,
                Rotation::Cw90,
                Rotation::Half,
                Rotation::Cw270,
            ]
            .into_iter()
            .any(|turn| {
                let small = downscale(&rotate::apply(&page, turn).unwrap(), 300).unwrap();
                small.size().unwrap() == expected.size().unwrap()
                    && small.data_bytes().unwrap() == expected.data_bytes().unwrap()
            });

            assert!(found, "{}", dir.display());
        }
    }

    /// Corners within a pixel of those of the upright rectangle given.
    fn assert_near(quad: Quad, [left, top, right, bottom]: [i32; 4]) {
        let expected = [(left, top), (right, top), (right, bottom), (left, bottom)];
        for (corner, (x, y)) in quad.into_iter().zip(expected) {
            assert!(
                (corner.x - x).abs() <= 1 && (corner.y - y).abs() <= 1,
                "{quad:?} is not {expected:?}"
            );
        }
    }

    #[test]
    fn a_pixel_at_the_threshold_is_not_text() {
        let block = Rect::new(100, 50, 200, 40);

        assert_eq!(
            boxes(&map(&[(block, 0.3)]), MAP).unwrap(),
            Vec::<Quad>::new()
        );
    }

    #[test]
    fn a_region_scoring_under_the_box_threshold_is_dropped() {
        let faint = Rect::new(100, 50, 200, 40);
        let clear = Rect::new(100, 200, 200, 40);

        let found = boxes(&map(&[(faint, 0.59), (clear, 0.61)]), MAP).unwrap();

        assert_eq!(found.len(), 1, "{found:?}");
        assert_near(found[0], [76, 176, 323, 263]);
    }

    #[test]
    fn a_sliver_is_dropped() {
        // Pixel centres 2 apart: under the 3 a region must be across.
        let sliver = Rect::new(100, 50, 200, 3);

        assert_eq!(
            boxes(&map(&[(sliver, 0.9)]), MAP).unwrap(),
            Vec::<Quad>::new()
        );
    }

    #[test]
    fn boxes_are_scaled_to_the_page_and_kept_inside_it() {
        // Unclipped, this block would start 24 left of and above the map.
        let map = map(&[(Rect::new(0, 0, 200, 40), 0.9)]);

        let found = boxes(&map, Size::new(1280, 960)).unwrap();

        // Twice as wide and three times as high as the map: 223.46 × 2 and
        // 63.46 × 3.
        assert_eq!(found.len(), 1, "{found:?}");
        assert_near(found[0], [0, 0, 447, 190]);
    }

    /// A page of one colour.
    fn page(width: i32, height: i32, [blue, green, red]: [f64; 3]) -> Mat {
        let colour = Scalar::new(blue, green, red, 0.0);
        Mat::new_size_with_default(Size::new(width, height), core::CV_8UC3, colour).unwrap()
    }

    #[test]
    fn the_model_gets_sides_in_multiples_of_32() {
        let shape = |width, height| input(&page(width, height, [255.0; 3])).unwrap().0;

        // An A4 page at 200 dpi.
        assert_eq!(shape(1654, 2339), [1, 3, 2336, 1664]);
        // Half way between two multiples goes to the even one.
        assert_eq!(shape(80, 112), [1, 3, 128, 64]);
        // The shortest side is at least 64: 40 × 100 grows to 64 × 160.
        assert_eq!(shape(100, 40), [1, 3, 64, 160]);
        // The longest at most 4000.
        assert_eq!(shape(5000, 2000), [1, 3, 1600, 4000]);
    }

    #[test]
    fn the_model_gets_normalised_planes_in_bgr_order() {
        let (_, data) = input(&page(64, 64, [255.0, 0.0, 51.0])).unwrap();

        // (value / 255 − mean) / std, the first mean and std going to blue.
        for (plane, expected) in data.chunks(64 * 64).zip([2.2489, -2.0357, -0.9156]) {
            assert!(
                plane.iter().all(|&value| (value - expected).abs() < 1e-3),
                "{} is not {expected}",
                plane[0]
            );
        }
        assert_eq!(data.len(), 3 * 64 * 64);
    }

    #[test]
    fn a_page_is_brought_down_to_200_dpi_and_never_up() {
        let size = |dpi| {
            downscale(&page(600, 900, [255.0; 3]), dpi)
                .unwrap()
                .size()
                .unwrap()
        };

        assert_eq!(size(300), Size::new(400, 600));
        assert_eq!(size(600), Size::new(200, 300));
        assert_eq!(size(150), Size::new(600, 900));
    }

    #[test]
    fn a_box_is_the_text_region_unclipped() {
        // Pixel centres from (100, 50) to (299, 89): 199 × 39, so each side
        // moves out by 199 × 39 × 1.5 / (2 × (199 + 39)) = 24.46.
        let map = map(&[(Rect::new(100, 50, 200, 40), 0.9)]);

        let found = boxes(&map, MAP).unwrap();

        assert_eq!(found.len(), 1, "{found:?}");
        assert_near(found[0], [76, 26, 323, 113]);
    }
}
