//! The pages of an existing PDF as images (TRUTH.md §16.4, ticket 26): MuPDF,
//! at the resolution the OCR reads.

use anyhow::{Context, Result, ensure};
use mupdf::{Colorspace, Document, Matrix};
use opencv::{
    core::{self, Mat, Vec3b},
    prelude::*,
};

use crate::pdf::update::Geometry;

/// Pixels per page the reader is willing to hold: 200 dpi on A2 is about 66 M.
const MAX_PIXELS: f64 = 100e6;
/// How far a render may differ from the page's size in points, in pixels:
/// MuPDF rounds the edges outwards.
const SLACK: f32 = 2.5;

pub struct Pages {
    document: Document,
}

impl Pages {
    pub fn open(bytes: &[u8]) -> Result<Self> {
        let document =
            Document::from_bytes(bytes, "application/pdf").context("MuPDF cannot open the file")?;
        Ok(Self { document })
    }

    pub fn count(&self) -> Result<usize> {
        Ok(self
            .document
            .page_count()
            .context("cannot count pages")?
            .max(0) as usize)
    }

    /// Page "index" (from 0) as an 8-bit BGR image of "dpi", upright. "page"
    /// is the page's geometry as the update reads it: the render must have the
    /// size that the text layer's transform assumes, or the layer would land in
    /// the wrong place without any error.
    pub fn render(&self, index: usize, dpi: u32, page: &Geometry) -> Result<Mat> {
        let [width, height] = crate::pdf::upright_size(page)?;
        let scale = dpi as f32 / 72.0;
        ensure!(
            f64::from(width * scale) * f64::from(height * scale) <= MAX_PIXELS,
            "the page is too large to read at {dpi} dpi"
        );
        let mupdf_page = self
            .document
            .load_page(i32::try_from(index)?)
            .with_context(|| format!("cannot load page {}", index + 1))?;
        let pixmap = mupdf_page
            .to_pixmap(
                &Matrix::new_scale(scale, scale),
                &Colorspace::device_rgb(),
                false,
                false,
            )
            .with_context(|| format!("cannot render page {}", index + 1))?;
        let (w, h) = (pixmap.width() as usize, pixmap.height() as usize);
        ensure!(
            (w as f32 - width * scale).abs() <= SLACK && (h as f32 - height * scale).abs() <= SLACK,
            "page {} renders as {w}x{h} pixels, not the {:.0}x{:.0} its boxes and rotation give",
            index + 1,
            width * scale,
            height * scale
        );
        ensure!(
            pixmap.n() == 3 && !pixmap.alpha(),
            "the render is not plain RGB"
        );
        let stride = usize::try_from(pixmap.stride()).context("negative stride")?;
        let samples = pixmap.samples();
        ensure!(samples.len() >= stride * (h - 1) + w * 3, "a short render");

        // The reader wants BGR, as imread gives it (§15.4): not RGB.
        let mut image = Mat::new_rows_cols_with_default(
            h as i32,
            w as i32,
            core::CV_8UC3,
            core::Scalar::all(0.0),
        )?;
        for y in 0..h {
            let row = image.at_row_mut::<Vec3b>(y as i32)?;
            let source = &samples[y * stride..y * stride + w * 3];
            for (out, rgb) in row.iter_mut().zip(source.as_chunks::<3>().0.iter()) {
                *out = Vec3b::from([rgb[2], rgb[1], rgb[0]]);
            }
        }
        Ok(image)
    }
}
