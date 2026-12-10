# 07 — Auto-rotation to upright

**Implements:** §7

## Tasks
- Axis detection (0/180 vs 90/270) with classic CV on a binarized, downscaled raw page.
- Up/down detection (0 vs 180):
  1. Try a classic heuristic and measure it on the fixtures.
  2. Integrate a small ONNX document-orientation classifier via OpenCV `dnn` (4-class 0/90/180/270, permissive licence; check the licence before shipping). Decide where the model file lives (embedded with `include_bytes!` vs installed alongside) and record the choice in TRUTH.md §7.
- Combine into `rotate::detect(&Mat) -> (Rotation, confidence)`; below the confidence threshold return 0° and log.
- Apply with `cv::rotate` (lossless 90° steps) before enhancement.

## Fixtures (expected)
document C 180°; document G 90° (confirm direction); document A, document D, notebook page 0°. Add synthetic cases by rotating each fixture by 90/180/270 and expecting the inverse.

## Done when
- 100 % correct on real fixtures and their synthetic rotations, or the page is left unrotated with a logged low confidence (never a wrong rotation).
- Runtime per page under 0.5 s.
