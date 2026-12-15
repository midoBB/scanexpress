//! Straightening and cropping of flatbed pages: the Canon has no deskew or
//! page-size detection of its own, so the page is found in the scan here.

use opencv::{
    core::{self, Mat, Point, Point2f, Rect, Scalar, Size, Vector},
    imgproc,
    prelude::*,
};

/// The longer side the page is looked for at.
const WORK: f64 = 800.0;

/// The share of the longer side, along each edge of the scan, in which no edge
/// of the page is looked for.
const MARGIN: f64 = 0.03;

/// How far, as a share of the longer side, the outline is grown on every side.
const PAD: f64 = 0.007;

/// A page smaller than this share of the scan is not trusted to be the page.
const MIN_SHARE: f64 = 0.04;

/// Turns the page found in an 8-bit BGR scan upright-straight and cuts the
/// background away. A scan in which no page is found is returned as it is.
pub fn fit(scan: &Mat) -> opencv::Result<Mat> {
    let Some(rect) = find_page(scan)? else {
        tracing::info!("no page found to crop");
        return scan.try_clone();
    };
    let size = rect.size;
    let mut angle = rect.angle;
    let (mut w, mut h) = (size.width, size.height);
    // The tilt is the smallest turn that makes the edges level or plumb, so
    // that a page is straightened and never turned a quarter on the way.
    if angle > 45.0 {
        angle -= 90.0;
        std::mem::swap(&mut w, &mut h);
    }
    if angle < -45.0 {
        angle += 90.0;
        std::mem::swap(&mut w, &mut h);
    }
    // minAreaRect's width and height follow its angle; (w, h) is the page as
    // it is after the turn, with its long side kept where it was.
    tracing::info!(angle, w, h, "cropping");
    let matrix = imgproc::get_rotation_matrix_2d(rect.center, f64::from(angle), 1.0)?;
    let mut turned = Mat::default();
    imgproc::warp_affine(
        scan,
        &mut turned,
        &matrix,
        scan.size()?,
        imgproc::INTER_CUBIC,
        core::BORDER_REPLICATE,
        Scalar::default(),
    )?;
    let centre = rect.center;
    let x = (centre.x - w / 2.0).round().max(0.0) as i32;
    let y = (centre.y - h / 2.0).round().max(0.0) as i32;
    let width = (w.round() as i32).min(turned.cols() - x).max(1);
    let height = (h.round() as i32).min(turned.rows() - y).max(1);
    Mat::roi(&turned, Rect::new(x, y, width, height))?.try_clone()
}

/// The page's bounding rectangle, tilt included, in the scan's own pixels.
///
/// A page is where the edges are: its outline, ruled lines, print and spine
/// make many, while the bench makes none. The edges are grown and joined into
/// blobs, so a page needs no closed outline of its own, and one laid flush
/// against the glass, with its edge on the rim of the scan, is found as well.
fn find_page(scan: &Mat) -> opencv::Result<Option<core::RotatedRect>> {
    let scale = WORK / f64::from(scan.cols().max(scan.rows()));
    let mut small = Mat::default();
    imgproc::resize(
        scan,
        &mut small,
        Size::new(0, 0),
        scale,
        scale,
        imgproc::INTER_AREA,
    )?;
    let mut gray = Mat::default();
    imgproc::cvt_color_def(&small, &mut gray, imgproc::COLOR_BGR2GRAY)?;
    let mut blurred = Mat::default();
    imgproc::gaussian_blur_def(&gray, &mut blurred, Size::new(5, 5), 0.0)?;
    let mut edges = Mat::default();
    imgproc::canny_def(&blurred, &mut edges, 30.0, 90.0)?;
    // The scanner's own shadow along the glass edge is not the page.
    let long = small.cols().max(small.rows());
    let margin = (f64::from(long) * MARGIN) as i32;
    let (cols, rows) = (edges.cols(), edges.rows());
    for strip in [
        Rect::new(0, 0, cols, margin),
        Rect::new(0, rows - margin, cols, margin),
        Rect::new(0, 0, margin, rows),
        Rect::new(cols - margin, 0, margin, rows),
    ] {
        Mat::roi_mut(&mut edges, strip)?.set_to_def(&Scalar::all(0.0))?;
    }
    let grow = |src: &Mat, size: i32, op: i32| -> opencv::Result<Mat> {
        let kernel =
            imgproc::get_structuring_element_def(imgproc::MORPH_ELLIPSE, Size::new(size, size))?;
        let mut out = Mat::default();
        imgproc::morphology_ex_def(src, &mut out, op, &kernel)?;
        Ok(out)
    };
    let grown = grow(&edges, 11, imgproc::MORPH_DILATE)?;
    let blobs = grow(&grown, 101, imgproc::MORPH_CLOSE)?;
    let mut contours = Vector::<Vector<Point>>::new();
    imgproc::find_contours_def(
        &blobs,
        &mut contours,
        imgproc::RETR_EXTERNAL,
        imgproc::CHAIN_APPROX_SIMPLE,
    )?;
    let mut sized = Vec::new();
    for contour in contours {
        sized.push((imgproc::contour_area_def(&contour)?, contour));
    }
    let Some(largest) = sized.iter().map(|(area, _)| *area).max_by(f64::total_cmp) else {
        return Ok(None);
    };
    if largest < MIN_SHARE * f64::from(small.cols()) * f64::from(small.rows()) {
        return Ok(None);
    }
    // The two halves of a book are two blobs, joined only by the spine.
    let mut points = Vector::<Point>::new();
    for (area, contour) in &sized {
        if *area >= largest / 4.0 {
            points.extend(contour.iter());
        }
    }
    // The blobs were grown by half the kernel; take that back, and let a page
    // that runs off the scan end at its rim, where its edge was not looked for.
    let near = margin * 3 / 2;
    let mut fitted = Vector::<Point>::new();
    for p in &points {
        fitted.push(p);
        if p.x < near {
            fitted.push(Point::new(0, p.y));
        }
        if p.y < near {
            fitted.push(Point::new(p.x, 0));
        }
        if p.x > cols - near {
            fitted.push(Point::new(cols - 1, p.y));
        }
        if p.y > rows - near {
            fitted.push(Point::new(p.x, rows - 1));
        }
    }
    let rect = imgproc::min_area_rect(&fitted)?;
    // The outline runs along the edge detector's line, a little inside the
    // page; a sliver of bench is better than a lost word.
    let pad = f64::from(long) * PAD;
    Ok(Some(core::RotatedRect {
        center: Point2f::new(
            (f64::from(rect.center.x) / scale) as f32,
            (f64::from(rect.center.y) / scale) as f32,
        ),
        size: core::Size2f::new(
            ((f64::from(rect.size.width) + 2.0 * pad) / scale) as f32,
            ((f64::from(rect.size.height) + 2.0 * pad) / scale) as f32,
        ),
        angle: rect.angle,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grey bench with a light page on it, turned by `tilt` degrees.
    fn scan_with_page(tilt: f32) -> Mat {
        let mut scan = Mat::new_rows_cols_with_default(
            1400,
            1000,
            core::CV_8UC3,
            Scalar::new(120.0, 120.0, 120.0, 0.0),
        )
        .unwrap();
        let rect = core::RotatedRect {
            center: Point2f::new(500.0, 700.0),
            size: core::Size2f::new(600.0, 900.0),
            angle: tilt,
        };
        let mut points = [Point2f::default(); 4];
        rect.points(&mut points).unwrap();
        let polygon: Vector<Point> = points
            .iter()
            .map(|p| Point::new(p.x.round() as i32, p.y.round() as i32))
            .collect();
        imgproc::fill_convex_poly_def(&mut scan, &polygon, Scalar::new(240.0, 240.0, 240.0, 0.0))
            .unwrap();
        for y in (300..1100).step_by(60) {
            imgproc::line_def(
                &mut scan,
                Point::new(300, y),
                Point::new(700, y),
                Scalar::new(60.0, 60.0, 60.0, 0.0),
            )
            .unwrap();
        }
        scan
    }

    #[test]
    fn a_tilted_page_is_cut_out_straight() {
        let page = fit(&scan_with_page(7.0)).unwrap();
        let (w, h) = (page.cols(), page.rows());
        assert!((590..=660).contains(&w), "width {w}");
        assert!((890..=960).contains(&h), "height {h}");
        // Only a sliver of the bench is left at the corners.
        for (x, y) in [(40, 40), (w - 41, 40), (40, h - 41), (w - 41, h - 41)] {
            let pixel = page.at_2d::<core::Vec3b>(y, x).unwrap();
            assert!(pixel[0] > 200, "bench at ({x}, {y}): {pixel:?}");
        }
    }

    #[test]
    fn a_page_flush_against_the_corner_of_the_glass_is_cut_out() {
        // The page's top and left edges are the rim of the scan, so there is
        // no edge there to find; its ruled lines and the shadow below and to
        // the right of it are.
        let mut scan = Mat::new_rows_cols_with_default(
            1400,
            1000,
            core::CV_8UC3,
            Scalar::new(120.0, 120.0, 120.0, 0.0),
        )
        .unwrap();
        imgproc::rectangle(
            &mut scan,
            Rect::new(0, 0, 640, 900),
            Scalar::new(240.0, 240.0, 240.0, 0.0),
            imgproc::FILLED,
            imgproc::LINE_8,
            0,
        )
        .unwrap();
        for y in (60..860).step_by(40) {
            imgproc::line_def(
                &mut scan,
                Point::new(40, y),
                Point::new(600, y),
                Scalar::new(60.0, 60.0, 60.0, 0.0),
            )
            .unwrap();
        }
        let page = fit(&scan).unwrap();
        let (w, h) = (page.cols(), page.rows());
        assert!((630..=700).contains(&w), "width {w}");
        assert!((890..=960).contains(&h), "height {h}");
    }

    #[test]
    fn a_scan_without_a_page_is_left_alone() {
        let bench = Mat::new_rows_cols_with_default(
            400,
            300,
            core::CV_8UC3,
            Scalar::new(120.0, 120.0, 120.0, 0.0),
        )
        .unwrap();
        let page = fit(&bench).unwrap();
        assert_eq!((page.cols(), page.rows()), (300, 400));
    }
}
