# 06 — V2 enhancement in OpenCV

**Implements:** §6, §10

## Tasks
- `enhance::v2(&Mat) -> Mat` implementing §6.2 exactly, constants in a `V2Params` struct with the documented defaults.
- Fixture tooling: a script (outside `src/`) that extracts `raw.png` from a scanner PDF (`pdfimages -png`) and creates `v2_ref.png` with the §6.4 ImageMagick recipe, into `fixtures/private/<name>/`.
- Comparison test: for each fixture, SSIM ≥ 0.98 and PSNR ≥ 35 dB against `v2_ref.png`; skip when fixtures are absent.
- Write side-by-side images (raw | reference | rust) to a temp folder for visual review.

## Notes
- ImageMagick `-modulate` saturation works in HSL; use OpenCV HLS. Small differences in resize filters are expected; the thresholds absorb them. If a fixture fails, fix the step, don't loosen the threshold without updating §6.4.
- Work in float (`CV_32F`) between steps 2 and 5 to avoid banding; convert to 8-bit once at the end.

## Done when
- All fixtures meet the thresholds; side-by-sides reviewed by the user.
- Runtime per 300 dpi A4 page is logged; target under 1 s on this machine.
