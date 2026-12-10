//! Lossless PDF writer (TRUTH.md §8).

use std::{fs, io::Write, path::Path, time::Instant};

use anyhow::{Context, Result, ensure};
use flate2::{Compression, write::ZlibEncoder};
use jiff::ZonedDateTime;
use opencv::{
    core::{self, Mat},
    imgproc,
    prelude::*,
};
use pdf_writer::{Content, Date, Filter, Finish, Name, Pdf, Rect, Ref, TextStr};

/// Writes the 8-bit BGR `pages`, in order, to a PDF at `path`.
pub fn write(path: &Path, pages: &[Mat], dpi: u32, scanned: &ZonedDateTime) -> Result<()> {
    ensure!(!pages.is_empty(), "a PDF needs at least one page");
    ensure!(dpi > 0, "the resolution must not be 0 dpi");
    ensure!(
        pages
            .iter()
            .all(|page| !page.empty() && page.typ() == core::CV_8UC3),
        "a PDF needs non-empty 8-bit colour pages"
    );

    let started = Instant::now();

    let mut refs = (1..).map(Ref::new);
    let mut next = move || refs.next().expect("fewer than 2^31 objects");
    let catalog = next();
    let tree = next();
    let mut pdf = Pdf::new();
    pdf.catalog(catalog).pages(tree);

    let mut kids = Vec::with_capacity(pages.len());
    for page in pages {
        let (page_id, image_id, content_id) = (next(), next(), next());
        kids.push(page_id);
        let (width, height) = (page.cols(), page.rows());
        let points = |pixels: i32| pixels as f32 * 72.0 / dpi as f32;
        let (width_pt, height_pt) = (points(width), points(height));

        let data = deflated_rgb(page)?;
        let mut xobject = pdf.image_xobject(image_id, &data);
        xobject.filter(Filter::FlateDecode);
        xobject.width(width).height(height).bits_per_component(8);
        xobject.color_space().device_rgb();
        xobject.finish();

        // An image is one unit square: stretch it over the whole page.
        let name = Name(b"Scan");
        let mut content = Content::new();
        content.transform([width_pt, 0.0, 0.0, height_pt, 0.0, 0.0]);
        content.x_object(name);
        pdf.stream(content_id, &content.finish());

        let mut leaf = pdf.page(page_id);
        leaf.parent(tree)
            .media_box(Rect::new(0.0, 0.0, width_pt, height_pt))
            .contents(content_id);
        leaf.resources().x_objects().pair(name, image_id);
    }
    let count = i32::try_from(kids.len()).context("too many pages")?;
    pdf.pages(tree).kids(kids).count(count);
    pdf.document_info(next())
        .producer(TextStr("ScanExpress"))
        .creation_date(pdf_date(scanned)?);

    let bytes = pdf.finish();
    fs::write(path, &bytes).with_context(|| format!("cannot write {}", path.display()))?;
    tracing::info!(
        path = %path.display(),
        pages = pages.len(),
        bytes = bytes.len(),
        elapsed = ?started.elapsed(),
        "pdf"
    );
    Ok(())
}

/// The local time of `time`, with its offset from UTC.
fn pdf_date(time: &ZonedDateTime) -> Result<Date> {
    let offset_minutes = time.offset().seconds() / 60;
    Ok(Date::new(u16::try_from(time.year())?)
        .month(u8::try_from(time.month())?)
        .day(u8::try_from(time.day())?)
        .hour(u8::try_from(time.hour())?)
        .minute(u8::try_from(time.minute())?)
        .second(u8::try_from(time.second())?)
        .utc_offset_hour(i8::try_from(offset_minutes / 60)?)
        .utc_offset_minute(u8::try_from((offset_minutes % 60).abs())?))
}

/// The pixels of an 8-bit BGR page as a zlib stream of RGB samples.
fn deflated_rgb(page: &Mat) -> Result<Vec<u8>> {
    let mut rgb = Mat::default();
    imgproc::cvt_color_def(page, &mut rgb, imgproc::COLOR_BGR2RGB)?;
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::default());
    zlib.write_all(rgb.data_bytes()?)?;
    Ok(zlib.finish()?)
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, process::Command};

    use opencv::core::{self, Vec3b};
    use tempfile::TempDir;

    use super::*;
    use crate::fixtures;

    fn painted(width: i32, height: i32, colour: impl Fn(i32, i32) -> Vec3b) -> Mat {
        let mut page =
            Mat::new_rows_cols_with_default(height, width, core::CV_8UC3, Default::default())
                .unwrap();
        for y in 0..height {
            for x in 0..width {
                *page.at_2d_mut::<Vec3b>(y, x).unwrap() = colour(x, y);
            }
        }
        page
    }

    /// A page whose every pixel and channel differ from its neighbours, so
    /// that swapped channels or shifted rows cannot go unnoticed.
    fn page(width: i32, height: i32) -> Mat {
        painted(width, height, |x, y| {
            Vec3b::from([(x * 7) as u8, (y * 11) as u8, 255 - (x + y) as u8])
        })
    }

    fn scan_time() -> ZonedDateTime {
        "2026-12-10T16:26:52+01:00[+01:00]".parse().unwrap()
    }

    fn written(pages: &[Mat], dpi: u32) -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.pdf");
        write(&path, pages, dpi, &scan_time()).unwrap();
        (dir, path)
    }

    /// The output of a poppler tool, or `None` to skip when it is not installed.
    fn poppler(command: &mut Command) -> Option<String> {
        let output = match command.output() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipped: {:?} is not installed", command.get_program());
                return None;
            }
            output => output.unwrap(),
        };
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        Some(String::from_utf8(output.stdout).unwrap())
    }

    #[test]
    fn the_embedded_images_are_the_pages_pixel_for_pixel() {
        let pages = [page(37, 23), page(16, 41)];
        let (dir, pdf) = written(&pages, 300);
        let prefix = dir.path().join("image");
        if poppler(Command::new("pdfimages").arg("-png").arg(&pdf).arg(&prefix)).is_none() {
            return;
        }
        for (index, page) in pages.iter().enumerate() {
            let image = fixtures::read(dir.path().join(format!("image-{index:03}.png")));
            assert_eq!(image.size().unwrap(), page.size().unwrap());
            assert_eq!(image.data_bytes().unwrap(), page.data_bytes().unwrap());
        }
    }

    #[test]
    fn each_page_is_one_rgb_image_at_the_scan_resolution_in_order() {
        let (_dir, pdf) = written(&[page(740, 410), page(300, 520)], 200);
        let Some(list) = poppler(Command::new("pdfimages").arg("-list").arg(&pdf)) else {
            return;
        };
        // page num type width height color comp bpc enc interp object ID x-ppi y-ppi size ratio
        let rows: Vec<String> = list
            .lines()
            .skip(2)
            .map(|line| {
                let columns: Vec<&str> = line.split_whitespace().collect();
                [0, 2, 3, 4, 5, 6, 7, 12, 13].map(|i| columns[i]).join(" ")
            })
            .collect();
        assert_eq!(
            rows,
            [
                "1 image 740 410 rgb 3 8 200 200",
                "2 image 300 520 rgb 3 8 200 200",
            ]
        );
    }

    #[test]
    fn the_metadata_is_the_producer_and_the_scan_time_alone() {
        let (_dir, pdf) = written(&[page(37, 23)], 300);
        let bytes = String::from_utf8_lossy(&std::fs::read(&pdf).unwrap()).into_owned();
        let info = bytes.split("/Producer").nth(1).expect("a producer");
        let info = info.split(">>").next().unwrap();
        assert_eq!(
            info.split_whitespace().collect::<Vec<_>>(),
            ["(ScanExpress)", "/CreationDate", "(D:20261210162652+01'00)"]
        );
        let Some(report) = poppler(Command::new("pdfinfo").arg("-isodates").arg(&pdf)) else {
            return;
        };
        let field = |name: &str| {
            let line = report.lines().find_map(|line| line.strip_prefix(name));
            line.map(str::trim)
        };
        assert_eq!(field("Producer:"), Some("ScanExpress"));
        assert_eq!(field("CreationDate:"), Some("2026-12-10T16:26:52+01"));
        for absent in [
            "Title:",
            "Subject:",
            "Keywords:",
            "Author:",
            "Creator:",
            "ModDate:",
        ] {
            assert_eq!(field(absent), None, "{report}");
        }
        assert_eq!(field("Metadata Stream:"), Some("no"));
    }

    #[test]
    fn a_document_it_cannot_write_faithfully_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.pdf");
        let grey =
            Mat::new_rows_cols_with_default(23, 37, core::CV_8UC1, Default::default()).unwrap();
        for (pages, dpi) in [
            (vec![], 300),
            (vec![page(37, 23), Mat::default()], 300),
            (vec![grey], 300),
            (vec![page(37, 23)], 0),
        ] {
            assert!(write(&path, &pages, dpi, &scan_time()).is_err());
            assert!(!path.exists());
        }
    }

    #[test]
    fn the_image_fills_its_page_the_right_way_up() {
        let (width, height) = (200, 120);
        // One colour per quarter, in BGR.
        let colour = |x: i32, y: i32| match (x < width / 2, y < height / 2) {
            (true, true) => Vec3b::from([0, 0, 255]),
            (false, true) => Vec3b::from([0, 255, 0]),
            (true, false) => Vec3b::from([255, 0, 0]),
            (false, false) => Vec3b::from([0, 0, 0]),
        };
        let (dir, pdf) = written(&[painted(width, height, colour)], 100);
        let prefix = dir.path().join("render");
        let mut render = Command::new("pdftoppm");
        render.args(["-png", "-singlefile", "-r", "100"]);
        if poppler(render.arg(&pdf).arg(&prefix)).is_none() {
            return;
        }
        let render = fixtures::read(prefix.with_extension("png"));
        assert_eq!((render.cols(), render.rows()), (width, height));
        // Two pixels in from every corner of every quarter.
        for x in [2, width / 2 - 3, width / 2 + 2, width - 3] {
            for y in [2, height / 2 - 3, height / 2 + 2, height - 3] {
                let shown = *render.at_2d::<Vec3b>(y, x).unwrap();
                assert_eq!(shown, colour(x, y), "at {x},{y}");
            }
        }
    }
}
