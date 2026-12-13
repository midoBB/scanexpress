# ScanExpress — Source of Truth

This file is the specification of ScanExpress, **rewritten from scratch in Rust**.
When this file and the code disagree, this file wins; change it deliberately, not silently.
The old Go implementation was removed at cut-over (ticket 14); it remains in the git history.

Work is split into tickets under [`tickets/`](tickets/). Each ticket names the sections of this file it implements.

**OCR (§15) is specified; only its inference runtime, models, text detection, line recognition, language merge and the PDF text layer are built; the scan flow does not call them yet. Standalone OCR of existing PDFs (§16, commands `ocr` and `ocrdir`) is specified and approved (ticket 25); `ocr FILE...` is built, with `--redo` (tickets 30 and 31), and so is `ocrdir` (ticket 32); their acceptance (ticket 33) is open.**

---

## 1. Purpose

ScanExpress drives a sheet-fed document scanner from the terminal and produces **one searchable PDF per document, at the best image quality the scanner and processing can give**. File size is not a goal: never trade quality for size.

## 2. Decisions (fixed)

| # | Decision | Notes |
|---|----------|-------|
| D1 | Rewrite from scratch in **Rust**. | Go code is removed at cut-over (ticket 14). |
| D2 | Image processing uses **OpenCV** (`opencv` crate, system OpenCV 4.x). | No ImageMagick at runtime. ImageMagick is only used to produce test reference images (§6.4). |
| D3 | The **V2 enhancement** (§6) is the baseline and the only enhancement mode. | The "strong" variant is rejected: it erased coloured backgrounds, form borders and stamps (document D, document G). |
| D4 | **AI file naming is dropped.** No Gemini, no glossary, no API keys, no network access of any kind. | `--no-ai`, `llm.*` config keys and `glossary.md` are gone. |
| D5 | Every page is **auto-rotated upright** using CV (§7). | Covers 90°, 180° and 270°. Seen in practice: 90° (document G), 180° (document C). |
| D6 | **Lossless end to end.** Pages are 8-bit RGB, kept lossless from scanner to PDF. No JPEG anywhere, no downscaling, no bit-depth reduction. | PDF images use Flate (lossless) compression. One exception, outside our control: the DS-740D itself sends colour pages as JPEG (§5.1), so "lossless" holds from the driver's output onward. |
| D7 | Scanning goes through the SANE `scanimage` CLI. | Proven with the Brother DS-740D (`brother5` backend). |
| D8 | Each PDF gets an **invisible OCR text layer**, French and Arabic, written natively in Rust (§15). The page image is untouched. Existing PDFs get the same layer on request, by `ocr` and `ocrdir` (§16). | Replaces "no OCR". The earlier poor results were ocrmypdf's; this follows the PaddleOCR models and logic of `inbox_ocr.py`. |
| D9 | OCR models and the text-layer font are **embedded in the binary**. | Keeps D4 at run time. Model files are committed to the repository; the build downloads ONNX Runtime (§15.2). If GitHub's file limits get in the way, the repository moves elsewhere. |

## 3. Out of scope

- AI or any network feature.
- OCR that runs by itself on existing PDFs: ScanExpress has no watcher or daemon. `ocr` and `ocrdir` (§16) run only when typed or called by a timer.
- OCR languages other than French and Arabic; handwriting accuracy targets; exporting text to other formats.
- Black-and-white or "strong / magic" modes.
- Blank-page removal, page-edge/perspective detection (phone photos), lossy compression options.
- Non-Linux platforms.

Future candidates are listed in §11, not built now.

## 4. User flow

1. Start: `scanexpress [-s|--select]`.
2. Check that `scanimage` is on `PATH`; exit with a clear message if not.
3. If a valid saved config exists (scanner device + title + existing save folder) and `--select` is not given, skip to step 6 and print the scanner, save folder and images folder in use.
4. Otherwise list scanners (`scanimage -L`) and let the user pick one. No scanners → exit with a clear message.
5. Ask for the save folder (create it if missing) and save the config.
6. Ask for the page count (default 1; arrows and `k/p` +1, `j/n` −1; invalid input → 1).
7. Ask simplex or duplex (`y`/`n`, Enter confirms).
8. For each page (sheet): wait for Enter, scan, then process (§6, §7, §15) and show progress.
9. After the last page: build the PDF (§8), place it (§9), show the final path or the error.
10. Esc or Ctrl+C quits at any prompt.

Two more commands work on PDFs that already exist and need no scanner: `scanexpress ocr FILE...` and `scanexpress ocrdir [DIR]` (§16). The bare `scanexpress` is the flow above.

Processing a page may run while the user feeds the next one; page order in the PDF must still match scan order.

## 5. Scanning

- Command per sheet, simplex:
  `scanimage --device-name=<dev> --format=png --output-file=<file> --resolution=<dpi> --mode=<colour mode> --source="Automatic Document Feeder(left aligned)" --AutoDeskew=yes --AutoDocumentSize=yes`
- Duplex: same, with `-b --batch-count=2` (one sheet, both sides; no `--output-file`) in the sheet's own folder and source `"Automatic Document Feeder(left aligned,Duplex)"`; the produced `out*.png` files are renamed to `page_<NNN>_A.png` / `page_<NNN>_B.png`, and **the renamed paths are the ones returned** (the Go version returned the stale `out*.png` paths — do not repeat that bug).
- Resolution: config `scan.resolution`, default **300** dpi. Colour mode: **`24bit Color[Fast]`**, the driver's only colour mode.
- Pages are written under `<images folder>/scan_<YYYYMMDD_HHMMSS>/`; page files sort into scan order.
- **Device re-resolution:** USB device names embed bus/device numbers (e.g. `brother5:bus2;dev2`) and change when the scanner is replugged. When a scan fails with `open of device`, re-list scanners and match by saved title (narrowed by driver prefix if several match); on a unique match, retry once and save the new device name to the config. Otherwise report the error, suggesting `--select`.

### 5.1 What the DS-740D and `brother5` support
Option list: [`docs/ds-740d-options.txt`](docs/ds-740d-options.txt) (brscan5 1.7.0).

- Resolution: 100, 150, 200, 300, 400, 600 and 1200 dpi. Brother specifies 600 dpi optical; 1200 is interpolated.
- Colour: 24-bit output (Brother specifies 48-bit internal processing). The other modes are black and white, true grey and error-diffused grey.
- No gamma option. Brightness and contrast are listed but inactive, in colour and in true grey.
- **Transfer is JPEG:** in colour the scanner sends one baseline JPEG per page over USB, with 4:2:0 chroma (colour at half the scan resolution) and the same fine quantisation tables at 300 and 600 dpi (mean step 6.3 luma, 8.8 chroma). Seen by capturing the USB reads; the driver offers no option to change it.
- `AutoDeskew` did not straighten a sheet fed about 20° off, and the end of the page was lost. Feed sheets straight.

### 5.2 300 against 600 dpi
One simplex sheet (a document with coloured table columns, stamps, handwriting and a signature, about 104 × 146 mm), fed straight at each resolution:

| | 300 dpi | 600 dpi |
|---|---|---|
| Scan time | 4.1 s | 7.8 s |
| V2 time (release build) | 0.16 s | 0.65 s |
| Handwriting | clear | no visible gain |
| Small print, stamp lettering | readable | slightly smoother, less grainy |

**300 dpi stays the default:** the gain at 600 dpi is too small for nearly twice the scan time. 600 dpi remains available through the config. The comparison first showed V2 shifting the colours of wide columns at 600 dpi, since fixed (§6.2); the 600 dpi results above are with the fix.

## 6. Enhancement — V2 baseline

### 6.1 Intent
Make the paper white and the ink crisp and vivid, **while keeping every printed element**: coloured column backgrounds, security patterns (guilloche), form borders, logos, stamps, signatures, handwriting.

### 6.2 Algorithm (per page, 8-bit RGB, full resolution)
Let W×H be the page size, scanned at `dpi`.

1. **Paper estimate (background):**
   1. Downscale to 4 % × 300/`dpi` (`INTER_AREA`): 4 % at 300 dpi, 2 % at 600, so the kernel below spans the same stretch of paper at any resolution.
   2. Grey-level **dilation** (per channel max) with an elliptical (disk) kernel of radius 20 px at that scale (41×41).
   3. Gaussian blur, σ = 8 px at that scale.
   4. Upscale back to exactly W×H (bilinear or bicubic).
   Dilation at large scale picks the brightest nearby value, so it follows only broad shading and tint, not printed areas.
2. **Flatten:** per channel, `out = clamp(255 · src / max(bg, 1))`.
3. **Levels:** per channel, black point 10 %, white point 92 %: `out = clamp(255 · (v − 25.5) / (234.6 − 25.5))`.
4. **Saturation:** ×1.35 in HSL (OpenCV HLS) saturation, hue and lightness unchanged. Saturation is not capped at 1 (the reference recipe does not cap it); only the resulting channels are clipped.
5. **Unsharp mask:** Gaussian σ = 1.0, amount 0.6, threshold 0.02; as in ImageMagick, only pixels where **twice** the difference exceeds the threshold (a difference over ≈ 2.5/255) are sharpened.
6. Output stays 8-bit RGB, same size.

All constants live in one struct with these defaults; they are not exposed in the config until a ticket says so.

### 6.3 Known limitations (accepted for now)
- A fold that crosses a large coloured area stays visible as a darker band (seen on a table row of document D).
- Very faint pencil may lighten. No document so far lost content.

### 6.4 Reference recipe (ImageMagick 7, for tests only)
This is the exact recipe that produced the approved V2 outputs, for 300 dpi pages (§6.2 step 1.1 gives the first `-resize` at other resolutions):

```sh
magick raw.png -resize 4% -morphology Dilate Disk:20 -blur 0x8 -resize WxH! bg.png
magick raw.png bg.png -compose Divide_Src -composite \
  -level 10%,92% -modulate 100,135 -unsharp 0x1+0.6+0.02 v2.png
```

The Rust implementation is accepted when its output matches this reference on the fixture set (§10) at **SSIM ≥ 0.98 and PSNR ≥ 35 dB per page**, and a side-by-side visual check shows no lost content.

## 7. Auto-rotation

- Every page is rotated to upright: one of 0°, 90°, 180°, 270°, applied with an exact (lossless) 90°-step rotation.
- Detection runs on the raw scan; rotation is applied before enhancement.
- **Step 1, axis (0/180 vs 90/270), classic CV:** text lines are horizontal when upright. Compare the variance of the row and column projection profiles of a binarized, downscaled page, after removing long strokes (form rules run both ways: straight ones by opening, bent or tilted ones as long thin connected strokes). The profiles are taken on 100 px tiles and their variances summed, so that neither the page layout nor a slight tilt, which smears the lines across a page but not across a tile, outweighs the lines. With under 2% ink, or no direction 1.5 times stronger than the other, the axis is unknown.
- **Step 2, which way up:** a local orientation classifier run through OpenCV `dnn`: PP-LCNet_x1_0_doc_ori (ONNX, four classes 0/90/180/270, Apache-2.0; provenance in `models/README.md`). It names the turn, and step 1 can only veto it. The model file is **embedded in the binary** (`include_bytes!`, 6.5 MiB): one file to install, nothing to locate at run time.
  - It sees the page twice: the centre crop it was trained on, and the whole page squeezed to its input square.
  - Measured, before ticket 24, on 640 pieces of the four scanned fixtures (whole pages and parts, in all orientations), at the 0.8 threshold: the crop alone turned none wrong but left 2 of the 16 whole pages unrotated; the squeezed page alone turned 2 pieces wrong; the rule below turned none wrong and all 16 whole pages right. The rule was chosen on these same documents, so this is not a measure of accuracy on new ones.
  - A classic heuristic (share of the ink outside the x-height of text lines that lies above it, over 0.5 when upright) was tried and rejected. At 1000 px the four fixtures gave 0.72, 0.63, 0.67, 0.49 upright and 0.29, 0.37, 0.45, 0.48 upside down; at 1800 px document D reversed (0.23 upright, 0.79 upside down).
- **Confidence rule:** rotate only if both views name the same turn, the axis of step 1 agrees with it, and the surer view gives it at least 0.8. Otherwise leave the page as scanned and log it. A wrong rotation is worse than none.
- Fully local, no network (D4).
- Fixture expectations: document C → 180°; document G → 90° clockwise (rotations are the clockwise turn applied); document H → 270°; document F → 180°; document A, document D, document B, document E, handwritten notebook page → 0°.
- **Limits found on two documents added for OCR (§10), fixed in step 1 (ticket 24):** the document E (a tilted Arabic form with much handwriting) was left as scanned in all four orientations, and one third-of-a-page piece of the French document F (one printed line between curved table rules) was turned the wrong way, though the whole page was right. In both the classifier was right or nearly so and step 1 was the culprit: on the schedule the whole-page profiles gave a ratio of 1.25 (tilt, and a block of print between blank margins), under 1.5, so the axis was unknown and vetoed every turn; on the document F piece the curved rules survived the straight-kernel removal and read as columns (ratio 0.43, the wrong axis). Tiling the profiles lifted the schedule to 2.3, and removing long thin strokes plus the 2% ink floor (the piece has 0.9%) leave the document F piece's axis unknown, so it is left as scanned. Both fixtures now carry an `expected.toml` (schedule 0°, document F 180°); the schedule is turned right in every orientation, and no part of either is turned wrong. That document F piece is not fixed but left as scanned, which the parts test already allows (§7: a wrong turn is worse than none), so no test was relaxed.

## 8. PDF

- One page per scanned image, in scan order (sheet number, then side A before B).
- Images embedded **lossless**: 8-bit RGB, Flate-compressed (PNG predictors allowed). No re-sampling.
- Page size from pixel size and dpi: `width_pt = W / dpi · 72`.
- Written natively in Rust (e.g. `pdf-writer` + `flate2`/`miniz_oxide`); no `img2pdf` dependency.
- Metadata: Producer "ScanExpress", CreationDate = scan time. Nothing else.
- The text layer (§15.5) adds no visible mark and does not change the image data.

## 9. Output placement

- File name: `scan_<YYYYMMDD_HHMMSS>.pdf` (scan start time).
- Destination: the save folder. **Never overwrite**: if the name exists, append `_2`, `_3`, … before `.pdf`.
- Move with rename, falling back to copy + delete across filesystems.
- The page folder is deleted only after the PDF is safely in place. On any failure, keep it and say where it is.

## 10. Test fixtures

Real scans of personal documents. **They must never be committed** (public repo).
- Location: `fixtures/private/` (git-ignored), or the folder in `SCANEXPRESS_FIXTURES`.
- Per fixture: `raw.png` (a 300 dpi scan, extracted from the scanner PDF), `v2_ref.png` (§6.4 recipe), `expected.toml` (rotation, notes).
- Current set: document A, document G, document C, document D, document B (French and Arabic print), document H (Arabic form), document F (dense French print), document E (Arabic form), handwritten notebook page (only the phone-processed image exists; use for rotation only).
- Tests that need fixtures skip cleanly when the folder is absent (CI).
- Text detection adds `det_input.png` (`v2_ref.png` upright, at 200 dpi) and `det_boxes.txt` (PaddleOCR's boxes on it), both written by `scripts/make-detection-ref.py`, which needs PaddleOCR 3.7.0.
- Line recognition adds, from `scripts/make-recognition-ref.py` (same needs): `rec_crops.txt` (size of PaddleOCR's crop of each box), `rec_crop_NNN.png` (the crops), `rec_fr.txt` and `rec_ar.txt` (what each box says, as French and as Arabic, in reading order; one line per box of `det_boxes.txt`).
- Acceptance (§15.8) adds `script.pdf` and `script.txt`: the page upright as an image-only PDF, run through the inbox-ocr script on a copy, and what `pdftotext` gives for it. Written by `scripts/make-acceptance-ref.py` (the script's own Python environment); `--no-backup`, copies only.
- OCR adds, per fixture, `text.txt`: strings that must be found in the output (amounts, dates, references, names; French and Arabic). One string per line under `# printed` or `# handwritten`; other `#` lines are comments. Matching ignores spaces, tatweel and vowel marks, applies Unicode NFKC, and treats curly and straight quotes alike. A string must lie within one line of `pdftotext`'s output. The strings are transcribed from the scan by eye, never from OCR output.

## 11. Future candidates (not scheduled)

- Paper estimate from paper pixels only (mask ink/print, inpaint) to remove folds across coloured areas.
- Crease detection and fading.
- Edge-preserving denoise; local contrast for faint ink (CLAHE on L).
- Blank-page removal for duplex backs.
- Cropping tractor-feed perforation strips.

## 12. Configuration

`~/.config/scanexpress/config.yaml` (XDG), compatible with existing files:

```yaml
scanner:
  device: brother5:bus2;dev2
  title: Brother DS-740D USB scanner
save:
  folder: /home/user/Documents/Inbox
images:
  folder: /var/tmp/scanexpress   # optional, default ~/.cache/scanexpress
scan:
  resolution: 300               # optional, new
ocr:                            # optional (§15)
  enabled: true                 # scan flow only; `ocr` and `ocrdir` ignore it (§16). Default true (ticket 22; the Arabic hand check and the real-document approval of §15.8 are still the user's)
  languages: [fr, ar]           # default, in order of preference
```

OCR resolution (200 dpi) and thread count are constants, not config keys.

- Unknown keys (e.g. the old `llm.*`) are ignored and preserved on save.
- Default values are not written back.

## 13. Logging

- File log at `~/.local/state/scanexpress/scanexpress.log` (the TUI owns the terminal).
- Log per page: scan command and duration, detected rotation and confidence, enhancement duration, OCR duration and line count, output size. Never log recognised text. Log every error with its context.

## 14. Build and release

- Rust stable, pinned in `mise.toml`. Linux only.
- OpenCV is linked dynamically; README lists the system packages (`libopencv-dev`, `clang`/`libclang` for the bindings).
- MuPDF (crate `mupdf`, §16) is compiled from the vendored source by `mupdf-sys` and linked statically: about 1.5 minutes on 6 cores and about 9 MB more binary, no system package beyond `clang`/`libclang`. Only the `base14-fonts` feature is on (no JS, HTML, EPUB, Tesseract). `mupdf-sys`'s bindgen loads libclang at run time, so `opencv` has `clang-runtime` on (cargo unifies the feature; without it the OpenCV build panics). It is AGPL-3.0, so the distributed binary is too (`licenses/`).
- ONNX Runtime is linked statically (§15.2). The first build downloads it; its licences are in `licenses/` and published with each release.
- **Binary size:** 187 MB (release build, not stripped; 180 MB stripped), of which the OCR models are 147 MB. It was 12 MB with the orientation model alone.
- A release build peaks at about 2.4 GB of memory in one compiler process, with the models embedded. On a machine short of memory, limit the jobs (`CARGO_BUILD_JOBS=2`).
- **One release target only: `x86_64-unknown-linux-gnu` (Linux x64, glibc).** No ARM of any kind, no musl.
  - Why glibc over musl: OpenCV is a large C++ library, and the binary links it dynamically from the system packages. Distribution OpenCV packages are built against glibc; a musl build would need OpenCV and its C++ runtime built from source and linked statically, for no gain on the machines this runs on.
- `cargo fmt --check`, `cargo clippy -D warnings` and `cargo test` gate every change.

## 15. OCR text layer

Origin: `~/inbox-ocr/inbox_ocr.py` ("the script") and [`docs/inbox-ocr-integration.md`](docs/inbox-ocr-integration.md). Where that note and this section differ, this section wins.

### 15.1 Scope
In the scan flow the PDF being built gets its text layer as it is written; nothing is re-read or modified.

Existing PDFs are touched only by the commands `ocr` and `ocrdir` (§16), never by the scan flow.

ScanExpress replaces `inbox-ocr`, which is deleted once §15.8 and §16's acceptance (ticket 33) pass (ticket 23). Its automatic OCR of the inbox is replaced by a timer that runs `ocrdir`, not by a watcher inside ScanExpress.

### 15.2 Inference runtime
The `ort` crate (ONNX Runtime), pinned to an exact version, runs detection and recognition. The orientation model stays on OpenCV `dnn`: §7 was measured on it.

Measured on 2026-12-10 with the official ONNX files, dummy input, release builds, 16-core machine. This shows what loads and runs, **not** accuracy.

| Model | OpenCV 4.10 `dnn` | `tract` 0.23.11 | `ort` 2.0.0-rc.10 (6 threads) |
|---|---|---|---|
| `PP-OCRv5_mobile_det`, 960×704 | runs, 340 ms | fails to load | runs, 180 ms |
| `PP-OCRv6_medium_rec`, 48×320 | fails to load | fails to load | runs, 33 ms |
| `PP-OCRv6_small_rec`, 48×320 | fails to load | fails to load | runs, 10 ms |
| `latin_PP-OCRv5_mobile_rec`, 48×320 | fails to load | runs, 19 ms | runs, 9 ms |
| `arabic_PP-OCRv5_mobile_rec`, 48×320 | fails to load | runs, 19 ms | runs, 9 ms |
| `PP-OCRv6_medium_det`, 960×704 | not tried | not tried | runs, 540 ms |

The last row was added by ticket 15, which reran the three chosen models (§15.3) on `ort` 2.0.0-rc.10 with 6 threads: output shapes as expected (18710 and 749 classes), 540, 25 and 5 ms (a separate run, so not comparable with the timings above).

- `ort` links ONNX Runtime statically (no new runtime package). Its `download-binaries` feature fetches a prebuilt library at build time, which needs a CPU with AVX2 to run.
- `ort` has no stable 2.0 release. **Pinned: `=2.0.0-rc.15`** (ONNX Runtime 1.31.0), the latest when ticket 16 was done.

Rerun by ticket 16 on the pinned version (2026-12-11, same machine, release build, 6 threads, dummy input, median of 7 runs): the three chosen models load and run, with the expected output shapes, in 466 ms (detection, 960×704), 25 ms (French, 48×320) and 9 ms (Arabic). Loading adds 0.1 to 0.25 s per model, once.

**No network (D4):** ONNX Runtime can be built with a telemetry sender on Linux from 1.30 on. The library downloaded for 1.31.0 has none (no HTTP or TLS code, no socket or name lookup calls), telemetry is also switched off in code, and no network system call was seen while the models ran. Check this again at every `ort` upgrade.

### 15.3 Models
**Best quality wins; size and speed do not decide** (§1). Official `PaddlePaddle/*_onnx` repositories on Hugging Face, unmodified, committed under `models/`. Provenance, SHA-256 and licence go in `models/README.md`.

| Role | Model | ONNX file size | Repository revision |
|---|---|---|---|
| Detection | `PP-OCRv6_medium_det` | 62.0 MB | `61323801669c338b7891481ec7bac61ce31b576a` |
| French | `PP-OCRv6_medium_rec` | 76.6 MB | `50c7eacafc52fa7bcf4194e8cd08e46f8558504b` |
| Arabic | `arabic_PP-OCRv5_mobile_rec` | 8.0 MB | `14aaedcd75825982689ecf5cd64ab33ee083215a` |

#### How they were chosen (ticket 15, 2026-12-10)
The eight scanned fixtures of §10 (all but the notebook page), upright, V2-enhanced with the reference recipe (§6.4) and downscaled to 200 dpi, through PaddleOCR 3.7.0 as the script runs it, the Arabic pass and the line merge included. 219 printed and 16 handwritten strings. "With digits" is the printed strings holding a digit (amounts, dates, references, phone numbers); "digits misread" is those read wrongly, the others not found being missed altogether. "Lines missed" counts printed strings that no output line even resembles (under 60 % of their characters). Time is per page on a 16-core machine with 6 threads, and counts detection twice (once per language).

| Detection | French | Printed found | Latin /136 | Arabic /83 | With digits /52 | Lines missed | Digits misread | Handwritten /16 | s/page |
|---|---|---|---|---|---|---|---|---|---|
| v5 mobile (script) | v6 medium (script) | 153 | 110 | 43 | 31 | 24 | 9 | 3 | 5.2 |
| v5 mobile | v5 server | 143 | 100 | 43 | 31 | 24 | 9 | 1 | 5.4 |
| **v6 medium** | **v6 medium** | **172** | **123** | **49** | **39** | **10** | **9** | **4** | 8.8 |
| v6 medium | v5 server | 164 | 115 | 49 | 38 | 10 | 10 | 1 | 8.8 |
| v5 server | v6 medium | 153 | 109 | 44 | 32 | 26 | 10 | 4 | 12.3 |
| v5 server | v5 server | 144 | 100 | 44 | 30 | 26 | 12 | 2 | 12.0 |

- **French:** `PP-OCRv6_medium_rec` beats `PP-OCRv5_server_rec` with every detector.
- **Detection:** `PP-OCRv6_medium_det` finds the most. Most of its lead over the script's detector is on one page, the document B (26 of 32 against 8), where the script's detector boxes words one by one and whole phrases are lost. On the other seven pages together the two are level (146 against 145 of 187).
- **Arabic:** no better model has an official release. PaddlePaddle publishes one Arabic recognition model in ONNX, this one; the only other in PaddleOCR's list is the older, less accurate v3, and no v6 or server model is listed as reading Arabic (the v6 and v5 server dictionaries hold no Arabic letters).
- **Known weakness:** the Arabic model drops numbers inside Arabic lines (years, article numbers); they are absent from its raw output. The merge (§15.4 step 6) keeps the Arabic reading for such lines, so those numbers are not searchable. The script does the same.
- **PaddleOCR-VL**, which PaddleOCR lists as reading Arabic, was not tried: it is a document vision-language model, not a recogniser that fits §15.4, and PaddlePaddle publishes no ONNX release of it.
- Handwriting and the typewriter print of the document G stay poor with every combination.
- The chosen detector finds 27 strings the script's setup does not, and loses 7 that it does (5 on the document H, 1 each on the document G and the document F). §15.8 therefore compares totals and has the losses approved.

### 15.4 Pipeline (per page, after §6)
1. Downscale the enhanced page to **200 dpi** (the script's value; resized with `INTER_AREA`). The PDF image stays at full resolution. A page scanned at 200 dpi or less is read as it is (the script would upscale it). Boxes are in the pixels of this image.
2. **Detection**, with the PaddleX `OCR` pipeline's settings, which differ from the model's `inference.yml` (confirmed in ticket 17 by printing the engine's resolved parameters): shortest side at least 64, longest at most 4000, sides rounded to multiples of 32 (halves to even), bilinear resize; scaled by 1/255, mean 0.485/0.456/0.406 and std 0.229/0.224/0.225, **applied in that order to B, G, R**.
3. **Boxes** (DB post-processing, OpenCV): threshold 0.3 (a pixel is text strictly above it, no dilation), box score 0.6 (the mean probability inside the region's minimum-area rectangle), unclip ratio 1.5, at most 3000 regions (from the model's `inference.yml`; the script's detector says 1000). A rectangle under 3 map pixels across is dropped, and under 5 once unclipped. Boxes are quadrilaterals. Unclipping grows the rectangle by `area × ratio / perimeter` on each side; no polygon-clipping crate (PaddleX offsets the polygon with `pyclipper`, in whole pixels). `PP-OCRv6_medium_det`'s own `inference.yml` says 0.2, 0.45 and 1.4: measured in ticket 15, it did no better overall (170 printed strings against 172, though 8 lines missed against 10). Measured in ticket 17: on the eight fixtures every box matches one of PaddleOCR's at IoU > 0.8, both ways, the worst at 0.88.
4. **Recognition** per box, one pass per language over the same boxes (detection runs once). **Crop** (PaddleX's `get_minarea_rect_crop`): the box's corners truncated to integers, its minimum-area rectangle, the corners put in the order of step 3, a perspective warp (bicubic, edges replicated) to a rectangle of the longer opposite sides truncated to integers; a crop with no area is dropped (it says nothing); one at least 1.5 times taller than wide is turned a quarter anticlockwise. No padding is added. Measured in ticket 18: the crops are pixel-identical to PaddleOCR's on the eight fixtures (618 crops). **Input**: the crop as BGR (both models' `inference.yml` say `img_mode: BGR`; PaddleX's default of RGB does not apply), resized bilinearly to height 48 and width ⌈48 × width / height⌉, scaled to −1…1 (`(x / 255 − 0.5) / 0.5`), zeros after it up to a width of at least 320 (and at most 3200, which a wider line is squeezed to). Lines go through six at a time, narrowest first, each batch as wide as its widest line, as PaddleX does: the padding changes some readings (with the crop fed as RGB, 79 % of lines came out the same as PaddleOCR's unbatched and 82 % batched; fed as BGR and batched, 100 %).
5. **Decoding:** greedy CTC: each step's best class, repeats of one class merged, then the blank (class 0) dropped. Classes are: blank, then the `character_dict` of the model's `inference.yml`, then space (counts checked: 749, 838, 18710). The Arabic model's output is in visual order: PaddleX puts it in reading order with python-bidi's `bidi.algorithm.get_display` (the pure-Python one, which PaddleX imports; the package's Rust one is not used) (the Unicode bidirectional algorithm's reordering, base direction from the first strong letter, mirrored brackets), and ScanExpress does the same with the `unicode-bidi` crate and a mirror table of the characters the Arabic dictionary holds, before step 6. Numbers come out as `get_display` gives them (a date `2025-11-19` as `19-11-2025`); §15.5's `visual_order` is what keeps dates intact in the text layer. Measured in ticket 18 (`--nocapture`): on the same boxes, all 618 lines (309 boxes, two languages) are the same strings as PaddleOCR's, and a batch's logits differ from Paddle's by under 0.0002.
6. **Merge**, as the script: boxes overlapping with IoU > 0.5 are one line; the Arabic reading wins if at least half its letters are Arabic, otherwise the first language's. Order by `round(y / 15)`, then x.

No text-line orientation, no unwarping: pages are already upright (§7). A page §7 left unrotated may get poor text.

### 15.5 Text layer
- Render mode 3 (invisible), one run per line, in the same page as the image.
- Font: **DejaVuSans**, embedded whole (Type0, Identity-H, with ToUnicode), licence recorded beside it. No subsetting (§1).
- Size 0.85 × box height, baseline 0.15 × box height above its bottom, horizontally scaled to the box width.
- Arabic: port the script's `visual_order` exactly (not full bidi: it keeps dates such as `2025-11-19` intact). No shaping.

### 15.6 Failure policy — a scan is never lost to OCR
If OCR fails (error or panic) on any page, the PDF is written **without any text layer**, the user is told, and the error is logged. Placement (§9) goes on as usual.

### 15.7 Resource use
OCR runs on the CPU with a fixed, bounded number of threads: one pool of 6, shared by the models.

### 15.8 Acceptance
On the fixtures, ScanExpress's output yields to `pdftotext` at least as many `text.txt` strings overall as the script's output. Every string the script's yields and ScanExpress's does not is listed, and the user approves the list. Arabic selection and search are checked by hand in a PDF viewer. OCR is on by default once this passes.

## 16. Standalone OCR (`ocr`, `ocrdir`)

**Status: approved by the user, 2026-12-11 (ticket 25). Lines marked [open] wait for the user or for the named ticket.**

Decided 2026-12-11: OCR of existing PDFs comes back, reversing §3 and §15.1 in part. Two commands, both plain-text (no TUI), neither needs `scanimage`:

- `scanexpress ocr [--lang fr,ar] [--redo] FILE...`: OCR each file in place.
- `scanexpress ocrdir [DIR] [-r] [--dry-run] [--lang fr,ar] [--redo]`: one pass over the `*.pdf` (any case, [open]) directly in DIR (default: the save folder), sorted by name.

The OCR itself is §15.4–§15.7: same models, same merge, same text layer, same 6-thread pool, one `Reader` for the whole run. What differs is where the page comes from and how the file is written.

### 16.1 Decisions
1. **Skipped PDFs** (ticket 29), each logged with its reason, never with text from the document: not a PDF, damaged or unreadable; encrypted; digitally signed (an update would void the signature); already done by ScanExpress (`/ScanExpressOCR`); already done by `inbox-ocr` (`/InboxOCR`; treated as done so the first `ocrdir` run does not redo an archive); has real text on any page (text drawn in a mode other than 3: born-digital; a mixed file is skipped whole, not page by page); has an invisible text layer and no marker (another tool's OCR, or a scan ScanExpress itself wrote with its layer: a second layer would double the text, and stripping content streams is out); modified in the last 30 s (still syncing); dotfiles. `--redo` overrides only the two "already done" reasons.
2. **No backup copy.** The original bytes stay as the prefix of the file (the layer is an incremental update, §16.2) and `--redo` truncates back to them. (`inbox-ocr` kept a copy for 30 days.)
3. **`ocr.enabled: false` stops only the scan flow.** The two commands run whenever typed.
4. **`ocrdir` is one run, not a watcher.** A systemd user timer calls it, replacing `inbox-ocr.path` and `.timer`. A `flock` allows one run at a time; a second says so and exits 0.
5. **Not recursive** unless `-r`, and then not into hidden [open] or linked subfolders. Symlinks are never followed out of the folder: a linked PDF is skipped as "a symbolic link" (what it points at is read if it is itself in the pass), even when it points inside the folder [open].
6. **Pages are read as rendered.** No §6 enhancement and no §7 rotation; a sideways page gets poor text (§15.4).

### 16.2 Writing
- The layer is appended as an **incremental update** after the last `%%EOF`; the original bytes are never changed. `/Info` gets `/ScanExpressOCR` (version, time) and `/ScanExpressOCRBase` (the original length). `/ScanExpressOCRHash` is the SHA-256 of those first bytes.
- `--redo` truncates to the original and runs again; the old file is only replaced by the usual commit. The base is `/ScanExpressOCRBase`, and the bytes before it must match the hash (a layer written before the marker kept one is refused). For an `inbox-ocr` file it is `/InboxOCRBase`, or without it the end of the revision the last trailer's `/Prev` points at. Either way the cut is refused (skipped, with the reason) if the newest `/Prev` is not the original's last `startxref` (something was appended after the layer), or if what is left still has a marker or another page count. The text gates of §16.1 then apply to what is left, so an invisible layer that `inbox-ocr` had replaced makes the file skipped.
- Page boxes map to the page's own coordinates: crop box, `/Rotate`, `/UserUnit`. The page's rotation is kept. The new content is wrapped in `q … Q`.
- **Commit** as `inbox-ocr` did: write a hidden temp file beside the target, verify it (same page count, sizes and rotations, marker present, original bytes are the prefix), fsync, check the original's mtime and size did not change meanwhile (else leave it: "changed while reading"), rename over it, fsync the folder, keep the mode. On error or panic the original is untouched and the temp file removed (§15.6 in spirit).
- A page with no text found is not an error. A file whose pages all have none gets the marker only, so it is not read again.
- The temporary file is named `.scanexpress-ocr-PID.tmp` beside the target (a symlink is followed); a process killed meanwhile leaves it, hidden, and the original untouched. The new file is read back from the disk and checked (bytes before the base equal the original, page count, sizes, rotations, marker, and text extractable by MuPDF from every page where lines were found); "unchanged" means the original's length, mtime, device and inode are as when it was read.
- A render whose size differs from the page's crop box, `/Rotate` and `/UserUnit` by more than 2.5 px fails the file (the layer would land in the wrong place); a page over 100 megapixels at 200 dpi fails it too.

### 16.3 Output and exit
One line per file (`FILE: done`, `FILE: skipped: reason`, `FILE: failed: error`; "changed while reading" is a skip), then a total (`3 files: 1 done, 1 skipped, 1 failed`). Exit 1 if any file failed, else 0. A failing file never stops the others. `ocrdir` also names the failed files at the end of the total (`…, 1 failed: PATH`). `--dry-run` lists go or skipped (total: `2 files: 1 to do, 1 skipped`), writes nothing and takes no lock. The lock is `~/.local/state/scanexpress/ocrdir.lock`, one for all folders. Models load only when a file needs OCR. Log time and line count per page, never text (§13).

### 16.4 Open
- Page renderer (ticket 26, decided by the user 2026-12-11): the `mupdf` crate renders every page, at 200 dpi by default (config). No direct image read, no subprocess. At the stored dpi it returns the scanner's pixels exactly; measurements in `docs/pdf-page-rendering.md`. It adds MuPDF, compiled from vendored source and linked statically (§14), and makes the distributed binary AGPL-3.0 (`licenses/`).
- [open] Acceptance (ticket 33): fixtures as image-only PDFs give at least the `text.txt` strings of the script's output, losses listed and approved; the user's trial on a copy of the inbox.
