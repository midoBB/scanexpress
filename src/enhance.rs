//! V2 page enhancement (TRUTH.md §6).

use std::time::Instant;

use opencv::{
    core::{self, Mat, Point, Scalar, Size},
    imgproc,
    prelude::*,
};

/// The resolution the paper estimate's scale is given for.
const BASE_DPI: f64 = 300.0;

/// The constants of TRUTH.md §6.2. Intensities are fractions of full scale.
#[derive(Debug, Clone, Copy)]
struct V2Params {
    /// Size of the paper estimate relative to a page scanned at [`BASE_DPI`].
    background_scale: f64,
    /// Radius of the dilation disk, in pixels of the paper estimate.
    dilate_radius: i32,
    /// Blur of the paper estimate, in its own pixels.
    background_sigma: f64,
    black_point: f64,
    white_point: f64,
    /// HSL saturation factor.
    saturation: f64,
    sharpen_sigma: f64,
    sharpen_amount: f64,
    /// Twice the difference from the blurred page must pass this for a pixel
    /// to be sharpened, as in ImageMagick's `-unsharp`.
    sharpen_threshold: f64,
}

impl Default for V2Params {
    fn default() -> Self {
        Self {
            background_scale: 0.04,
            dilate_radius: 20,
            background_sigma: 8.0,
            black_point: 0.10,
            white_point: 0.92,
            saturation: 1.35,
            sharpen_sigma: 1.0,
            sharpen_amount: 0.6,
            sharpen_threshold: 0.02,
        }
    }
}

/// Whitens the paper and strengthens the ink of an 8-bit BGR page scanned at
/// `dpi`. The result has the same size and type.
pub fn v2(src: &Mat, dpi: u32) -> opencv::Result<Mat> {
    if src.empty() || src.typ() != core::CV_8UC3 {
        return Err(opencv::Error::new(
            core::StsUnsupportedFormat,
            "enhancement needs a non-empty 8-bit colour page",
        ));
    }
    let started = Instant::now();
    let mut params = V2Params::default();
    // The dilation disk has to span the same stretch of paper at any
    // resolution, or it takes the middle of a wide coloured area for paper.
    params.background_scale *= BASE_DPI / f64::from(dpi);

    // Floating point from here on, so that no step bands. Intensities are in
    // 0..1, the range OpenCV expects of a float image.
    let page = to_unit_float(src)?;
    let paper = paper_estimate(&page, &params)?;
    let flat = flatten(&page, &paper)?;
    let levelled = levels(&flat, &params)?;
    let saturated = saturate(&levelled, &params)?;
    let sharp = unsharp(&saturated, &params)?;

    let mut out = Mat::default();
    sharp.convert_to(&mut out, core::CV_8U, 255.0, 0.0)?;
    tracing::info!(
        width = out.cols(),
        height = out.rows(),
        elapsed = ?started.elapsed(),
        "enhance"
    );
    Ok(out)
}

fn to_unit_float(src: &Mat) -> opencv::Result<Mat> {
    let mut out = Mat::default();
    src.convert_to(&mut out, core::CV_32F, 1.0 / 255.0, 0.0)?;
    Ok(out)
}

/// The brightness of the bare paper under every pixel: it follows broad
/// shading and tint, not what is printed.
fn paper_estimate(page: &Mat, params: &V2Params) -> opencv::Result<Mat> {
    let scaled = |side: i32| ((f64::from(side) * params.background_scale).round() as i32).max(1);
    let mut small = Mat::default();
    imgproc::resize(
        page,
        &mut small,
        Size::new(scaled(page.cols()), scaled(page.rows())),
        0.0,
        0.0,
        imgproc::INTER_AREA,
    )?;

    let side = 2 * params.dilate_radius + 1;
    let disk = imgproc::get_structuring_element(
        imgproc::MORPH_ELLIPSE,
        Size::new(side, side),
        Point::new(-1, -1),
    )?;
    let mut dilated = Mat::default();
    imgproc::dilate(
        &small,
        &mut dilated,
        &disk,
        Point::new(-1, -1),
        1,
        core::BORDER_CONSTANT,
        imgproc::morphology_default_border_value()?,
    )?;

    let blurred = blur(&dilated, params.background_sigma)?;
    // Never divide by less than one grey level. Bilinear upscaling cannot
    // undershoot this floor.
    let mut floored = Mat::default();
    core::max(&blurred, &Scalar::all(1.0 / 255.0), &mut floored)?;
    let mut paper = Mat::default();
    imgproc::resize(
        &floored,
        &mut paper,
        page.size()?,
        0.0,
        0.0,
        imgproc::INTER_LINEAR,
    )?;
    Ok(paper)
}

fn blur(src: &Mat, sigma: f64) -> opencv::Result<Mat> {
    let mut out = Mat::default();
    imgproc::gaussian_blur(
        src,
        &mut out,
        Size::default(),
        sigma,
        sigma,
        core::BORDER_REPLICATE,
    )?;
    Ok(out)
}

/// Divides the page by its paper, which turns the paper white.
fn flatten(page: &Mat, paper: &Mat) -> opencv::Result<Mat> {
    let mut flat = Mat::default();
    core::divide2(page, paper, &mut flat, 1.0, -1)?;
    clamp(&flat)
}

fn levels(src: &Mat, params: &V2Params) -> opencv::Result<Mat> {
    let gain = 1.0 / (params.white_point - params.black_point);
    let mut out = Mat::default();
    src.convert_to(&mut out, -1, gain, -params.black_point * gain)?;
    clamp(&out)
}

fn clamp(src: &Mat) -> opencv::Result<Mat> {
    // `threshold` is many times faster than `core::min` and `core::max`.
    let mut low = Mat::default();
    imgproc::threshold(src, &mut low, 0.0, 0.0, imgproc::THRESH_TOZERO)?;
    let mut out = Mat::default();
    imgproc::threshold(&low, &mut out, 1.0, 0.0, imgproc::THRESH_TRUNC)?;
    Ok(out)
}

fn saturate(src: &Mat, params: &V2Params) -> opencv::Result<Mat> {
    let mut hls = Mat::default();
    imgproc::cvt_color(src, &mut hls, imgproc::COLOR_BGR2HLS, 0)?;
    let mut boosted = Mat::default();
    core::multiply(
        &hls,
        &Scalar::new(1.0, 1.0, params.saturation, 0.0),
        &mut boosted,
        1.0,
        -1,
    )?;
    // Saturation may now pass 1, as it does in the reference recipe (§6.4):
    // the channels it pushes out of range are clipped by the 8-bit output.
    let mut out = Mat::default();
    imgproc::cvt_color(&boosted, &mut out, imgproc::COLOR_HLS2BGR, 0)?;
    Ok(out)
}

/// Unsharp mask that leaves faint differences, mostly paper grain, as they are.
fn unsharp(src: &Mat, params: &V2Params) -> opencv::Result<Mat> {
    let blurred = blur(src, params.sharpen_sigma)?;

    let mut sharp = Mat::default();
    core::add_weighted(
        src,
        1.0 + params.sharpen_amount,
        &blurred,
        -params.sharpen_amount,
        0.0,
        &mut sharp,
        -1,
    )?;

    let mut difference = Mat::default();
    core::absdiff(src, &blurred, &mut difference)?;
    // The threshold applies to twice the difference.
    let mut faint = Mat::default();
    core::compare(
        &difference,
        &Scalar::all(params.sharpen_threshold / 2.0),
        &mut faint,
        core::CMP_LE,
    )?;
    src.copy_to_masked(&mut sharp, &faint)?;
    Ok(sharp)
}

#[cfg(test)]
mod reference_tests;

#[cfg(test)]
mod tests {
    use opencv::core::{self, Mat, Rect, Scalar, Vec3b};

    use super::*;

    /// A page of one BGR colour with solid blocks painted on it.
    fn page(paper: [u8; 3], blocks: &[(Rect, [u8; 3])]) -> Mat {
        let scalar = |c: [u8; 3]| Scalar::new(c[0].into(), c[1].into(), c[2].into(), 0.0);
        let mut page =
            Mat::new_rows_cols_with_default(1000, 800, core::CV_8UC3, scalar(paper)).unwrap();
        for &(rect, colour) in blocks {
            opencv::imgproc::rectangle(&mut page, rect, scalar(colour), -1, 8, 0).unwrap();
        }
        page
    }

    fn pixel(mat: &Mat, x: i32, y: i32) -> [u8; 3] {
        mat.at_2d::<Vec3b>(y, x).unwrap().0
    }

    fn assert_near(actual: [u8; 3], expected: [u8; 3]) {
        let near = actual
            .iter()
            .zip(expected)
            .all(|(&a, e)| a.abs_diff(e) <= 1);
        assert!(near, "{actual:?} is not {expected:?}");
    }

    const BLOCK: Rect = Rect::new(300, 400, 80, 80);

    #[test]
    fn tinted_paper_turns_white_at_the_same_size() {
        let out = v2(&page([205, 225, 235], &[]), 300).unwrap();

        assert_eq!(
            (out.rows(), out.cols(), out.typ()),
            (1000, 800, core::CV_8UC3)
        );
        assert!(out.data_bytes().unwrap().iter().all(|&v| v == 255));
    }

    #[test]
    fn grey_ink_darkens_by_the_levels() {
        let out = v2(&page([255; 3], &[(BLOCK, [128; 3])]), 300).unwrap();

        // 255 · (128 − 25.5) / (234.6 − 25.5) = 125
        assert_near(pixel(&out, 340, 440), [125; 3]);
    }

    #[test]
    fn coloured_ink_gains_saturation() {
        let out = v2(&page([255; 3], &[(BLOCK, [180, 120, 100])]), 300).unwrap();

        // Levels give (188.4, 115.2, 90.8): HSL lightness 139.6, saturation
        // 0.423. Saturation × 1.35 at the same hue and lightness:
        assert_near(pixel(&out, 340, 440), [206, 107, 74]);
    }

    #[test]
    fn vivid_ink_is_not_capped_at_full_saturation() {
        let out = v2(&page([255; 3], &[(BLOCK, [100, 160, 220])]), 300).unwrap();

        // Levels give (90.9, 164.0, 237.2): saturation 0.804, × 1.35 = 1.086.
        // Only the channels are clipped; capping saturation would give blue 73.
        assert_near(pixel(&out, 340, 440), [65, 164, 255]);
    }

    #[test]
    fn strong_edges_are_sharpened() {
        let out = v2(&page([255; 3], &[(BLOCK, [128; 3])]), 300).unwrap();

        // Just inside the block, a σ = 1 blur takes 30 % of its value from
        // the white outside: 164, so 125 + 0.6 · (125 − 164) = 102.
        assert_near(pixel(&out, 300, 440), [102; 3]);
    }

    #[test]
    fn soft_edges_past_half_the_threshold_are_sharpened() {
        // 225 becomes 243 after the levels. At the edge it is 3.5 from the
        // blurred page, over the 2.55 cut-off: 243 − 0.6 · 3.5 = 241.
        let out = v2(&page([255; 3], &[(BLOCK, [225; 3])]), 300).unwrap();

        assert_eq!(pixel(&out, 300, 440), [241; 3]);
    }

    #[test]
    fn faint_edges_are_not_sharpened() {
        // 230 becomes 249 after the levels: 6 below the white around it, so
        // the difference from the blurred page at the edge is under 2.
        let out = v2(&page([255; 3], &[(BLOCK, [230; 3])]), 300).unwrap();

        assert_near(pixel(&out, 300, 440), [249; 3]);
        assert_near(pixel(&out, 340, 440), [249; 3]);
    }

    #[test]
    fn a_wide_coloured_area_keeps_its_colour_at_600_dpi() {
        // A lavender column 59 mm wide, as a 600 dpi scan holds it. Levels and
        // saturation of the bare colour, with white paper around it, give the
        // value expected in its middle.
        let mut scan =
            Mat::new_rows_cols_with_default(3200, 2400, core::CV_8UC3, Scalar::all(255.0)).unwrap();
        let column = Rect::new(500, 600, 1400, 2000);
        let lavender = Scalar::new(200.0, 160.0, 170.0, 0.0);
        opencv::imgproc::rectangle(&mut scan, column, lavender, -1, 8, 0).unwrap();

        let out = v2(&scan, 600).unwrap();

        // Levels give (212.8, 164.0, 176.2): HSL lightness 188.4, saturation
        // 0.367. Saturation × 1.35 at the same hue and lightness:
        assert_near(pixel(&out, 1200, 1600), [221, 155, 172]);
    }

    #[test]
    fn rejects_anything_but_8_bit_colour() {
        let grey =
            Mat::new_rows_cols_with_default(10, 10, core::CV_8UC1, Scalar::all(0.0)).unwrap();

        assert!(v2(&grey, 300).is_err());
        assert!(v2(&Mat::default(), 300).is_err());
    }
}
