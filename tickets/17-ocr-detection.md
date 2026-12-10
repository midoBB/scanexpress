# 17 — Text detection

**Implements:** §15.4 steps 1–3

## Tasks
- First, confirm the detection settings the script really uses (print the engine's resolved parameters) and correct §15.4 if they differ.
- Downscale, preprocess, run, DB post-processing, quadrilateral boxes in page pixels.

## Done when
- Unit tests on synthetic probability maps (threshold, score, unclip).
- On fixtures, boxes match PaddleOCR's for the same page (IoU > 0.8 for at least 95 % of them).
