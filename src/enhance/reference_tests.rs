//! Compares V2 with the ImageMagick reference of TRUTH.md §6.4 on the private
//! fixtures (§10). Run with `--nocapture` for the figures.

use std::{env, fs, path::PathBuf, time::Instant};

use opencv::{
    core::{self, Mat, Scalar, Size, Vector},
    imgcodecs, imgproc,
    prelude::*,
};

use super::v2;
use crate::fixtures::{self, read};

const MIN_SSIM: f64 = 0.98;
const MIN_PSNR: f64 = 35.0;

/// An A4 page at 300 dpi.
const A4: Size = Size::new(2480, 3508);

/// Mean structural similarity over the three channels, with the usual 11×11
/// Gaussian window of σ = 1.5.
fn ssim(a: &Mat, b: &Mat) -> opencv::Result<f64> {
    let float = |m: &Mat| -> opencv::Result<Mat> {
        let mut out = Mat::default();
        m.convert_to(&mut out, core::CV_32F, 1.0, 0.0)?;
        Ok(out)
    };
    let window = |m: &Mat| -> opencv::Result<Mat> {
        let mut out = Mat::default();
        imgproc::gaussian_blur(
            m,
            &mut out,
            Size::new(11, 11),
            1.5,
            1.5,
            core::BORDER_REFLECT_101,
        )?;
        Ok(out)
    };
    let product = |x: &Mat, y: &Mat| -> opencv::Result<Mat> {
        let mut out = Mat::default();
        core::multiply(x, y, &mut out, 1.0, -1)?;
        Ok(out)
    };
    // x · wx + y · wy + offset
    let weighted = |x: &Mat, wx: f64, y: &Mat, wy: f64, offset: f64| -> opencv::Result<Mat> {
        let mut out = Mat::default();
        core::add_weighted(x, wx, y, wy, 0.0, &mut out, -1)?;
        let mut shifted = Mat::default();
        core::add(
            &out,
            &Scalar::all(offset),
            &mut shifted,
            &core::no_array(),
            -1,
        )?;
        Ok(shifted)
    };

    let (c1, c2) = ((0.01 * 255.0_f64).powi(2), (0.03 * 255.0_f64).powi(2));
    let (a, b) = (float(a)?, float(b)?);
    let (mean_a, mean_b) = (window(&a)?, window(&b)?);
    let mean_aa = product(&mean_a, &mean_a)?;
    let mean_bb = product(&mean_b, &mean_b)?;
    let mean_ab = product(&mean_a, &mean_b)?;
    let var_a = weighted(&window(&product(&a, &a)?)?, 1.0, &mean_aa, -1.0, 0.0)?;
    let var_b = weighted(&window(&product(&b, &b)?)?, 1.0, &mean_bb, -1.0, 0.0)?;
    let covariance = weighted(&window(&product(&a, &b)?)?, 1.0, &mean_ab, -1.0, 0.0)?;

    let numerator = product(
        &weighted(&mean_ab, 2.0, &mean_ab, 0.0, c1)?,
        &weighted(&covariance, 2.0, &covariance, 0.0, c2)?,
    )?;
    let denominator = product(
        &weighted(&mean_aa, 1.0, &mean_bb, 1.0, c1)?,
        &weighted(&var_a, 1.0, &var_b, 1.0, c2)?,
    )?;
    let mut map = Mat::default();
    core::divide2(&numerator, &denominator, &mut map, 1.0, -1)?;
    let mean = core::mean(&map, &core::no_array())?;
    Ok((mean[0] + mean[1] + mean[2]) / 3.0)
}

/// Writes raw | reference | rust for the visual check.
fn write_side_by_side(name: &str, pages: [&Mat; 3]) -> PathBuf {
    let dir = env::temp_dir().join("scanexpress-v2");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    let pages: Vector<Mat> = pages.into_iter().cloned().collect();
    let mut joined = Mat::default();
    core::hconcat(&pages, &mut joined).unwrap();
    let file = path.to_str().expect("UTF-8 temp path");
    assert!(imgcodecs::imwrite(file, &joined, &Vector::new()).unwrap());
    path
}

#[test]
fn matches_the_reference_on_every_fixture() {
    let fixtures = fixtures::holding(&["raw.png", "v2_ref.png"]);
    if fixtures.is_empty() {
        eprintln!("skipped: no fixtures in {}", fixtures::dir().display());
        return;
    }

    let mut failures = Vec::new();
    for dir in &fixtures {
        let name = dir.file_name().unwrap().to_string_lossy();
        let raw = read(dir.join("raw.png"));
        let reference = read(dir.join("v2_ref.png"));

        let started = Instant::now();
        let out = v2(&raw, 300).unwrap();
        let elapsed = started.elapsed();

        let ssim = ssim(&out, &reference).unwrap();
        let psnr = core::psnr(&out, &reference, 255.0).unwrap();
        let path = write_side_by_side(&name, [&raw, &reference, &out]);
        let figures = format!("{name}: SSIM {ssim:.4}, PSNR {psnr:.2} dB");
        eprintln!("{figures}, {elapsed:.0?}, {}", path.display());
        if ssim < MIN_SSIM || psnr < MIN_PSNR {
            failures.push(figures);
        }
    }

    let mut a4 = Mat::default();
    let raw = read(fixtures[0].join("raw.png"));
    imgproc::resize(&raw, &mut a4, A4, 0.0, 0.0, imgproc::INTER_CUBIC).unwrap();
    let started = Instant::now();
    v2(&a4, 300).unwrap();
    eprintln!("A4 at 300 dpi: {:.0?}", started.elapsed());

    assert!(failures.is_empty(), "below the thresholds: {failures:#?}");
}
