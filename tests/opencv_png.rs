//! Smoke test: the system OpenCV is linked and can write and read a PNG.

use opencv::{
    core::{self, Mat, Scalar, Vector},
    imgcodecs,
    prelude::*,
};

#[test]
fn png_round_trip_is_lossless() -> opencv::Result<()> {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("page.png");
    let path = path.to_str().expect("UTF-8 temp path");

    // OpenCV stores channels as BGR.
    let page =
        Mat::new_rows_cols_with_default(2, 3, core::CV_8UC3, Scalar::new(10.0, 128.0, 250.0, 0.0))?;
    assert!(imgcodecs::imwrite(path, &page, &Vector::new())?);

    let loaded = imgcodecs::imread(path, imgcodecs::IMREAD_COLOR)?;
    assert_eq!((loaded.rows(), loaded.cols()), (2, 3));
    assert_eq!(loaded.typ(), core::CV_8UC3);
    assert_eq!(loaded.data_bytes()?, [10, 128, 250].repeat(6));
    Ok(())
}
