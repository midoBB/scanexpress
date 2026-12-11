# Inbox OCR integration — feasibility and design notes

> **Superseded in part (2026-12-11).** The existing-PDF mode (section 4 of the delivery order, "D. Existing-PDF data flow" and its flags in "F") is superseded by TRUTH.md §16: no backup copy, `pdfium-render` not fixed (ticket 26), markers `/ScanExpressOCR`, commands `ocr` and `ocrdir`. The scan-time parts still stand, with §15 winning where they differ.

## Context

Question: can the work in `~/inbox-ocr/` (`inbox_ocr.py`, a single ~467-line Python script) be added to this Rust codebase, with the goal of **OCRing the PDF ScanExpress just produced**?

Constraints/preferences confirmed:

- OCR the PDF ScanExpress just produced (primary goal).
- Native Rust.
- PDF mutation + invisible text layer is in scope (acknowledged as medium-hard / main engineering risk).
- Arabic/RTL handling is required.
- Shipping ONNX models inside the final binary is acceptable.
- No new code in this document; this is a findings/design note only.

## What `inbox_ocr.py` does

A batch, in-place tool that makes scanned PDFs searchable by adding an invisible OCR text layer.

- **Targets**: explicit files, or PDFs in an inbox directory (skips dotfiles and files modified in the last 30 s to avoid syncing files).
- **Skips/safety gates**: encrypted PDFs; digitally signed PDFs (`/AcroForm` `/SigFlags`); PDFs already marked done (`/InboxOCR` metadata), unless `--redo`; PDFs that already contain real text. It detects "text that is only an invisible OCR layer" (render mode 3) so such layers can be replaced rather than treated as real text.
- **OCR engine**: PaddleOCR 3.x on CPU. Models are pinned explicitly (not `lang` autodetect): `PP-OCRv6_medium_rec` for `fr`, `arabic_PP-OCRv5_mobile_rec` for `ar`, and `PP-OCRv5_mobile_det` for detection. One OCR pass per configured language.
- **Rendering for OCR**: renders each page with `pypdfium2` at configurable DPI (default 200).
- **Line merge**: per language results are merged by bounding-box IoU (> 0.5) with an Arabic heuristic (an Arabic-reading line wins for Arabic text; otherwise the preferred language wins). Lines are sorted by y then x.
- **Arabic/RTL**: `visual_order()` rewrites Arabic runs into visual order (reverses Arabic runs / run order for RTL lines, keeps number/Latin runs intact) because glyphs are laid out left-to-right in the overlay. This is a pragmatic hack, not full Unicode bidi/shaping.
- **Overlay**: builds an invisible-text PDF with `reportlab` using DejaVuSans (`/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf`, Latin+Arabic coverage). Text is render mode 3 (invisible), horizontally scaled to the OCR box width, positioned over the page.
- **Geometry**: accounts for cropbox and page rotation (`/Rotate` 0/90/180/270). The overlay is built in the visual/upright space and mapped back with a transform; `/Rotate` itself is preserved.
- **PDF write strategy (key safety property)**: opens the original as a pypdf incremental writer (`PdfWriter(..., incremental=True)`), so original bytes are kept as-is and the text layer + metadata are appended. Metadata records `/InboxOCR` (marker + model/time) and `/InboxOCRBase` (original byte length).
- **Verification before swap**: re-opens output; checks page count, page sizes, rotations, marker present; renders every page with pdfium; confirms OCR text probe is present (with a relaxed length check for Arabic reordering); confirms the original byte prefix is preserved verbatim.
- **Commit**: optional backup copy to `~/.local/state/inbox-ocr/originals` (pruned by `--keep-days`), mtime/size guard to ensure the original did not change during processing, atomic `os.replace`, then fsync of the directory. On any error the original is left untouched; temp file is cleaned up.
- **Redo**: can strip its own previous incremental layer (by `/InboxOCRBase` byte offset, falling back to previous `%%EOF`) and re-OCR.
- **CLI**: `files... | --inbox`, `--lang`, `--redo`, `--threads`, `--dpi`, `--backup-dir`, `--keep-days`, `--no-backup`.

Dependencies it relies on: `paddleocr` (+ Paddle models), `pypdfium2`, `pypdf`, `reportlab`, `numpy`, `pdftotext` (poppler), and DejaVuSans.

## Current ScanExpress state (relevant parts)

- Rust rewrite of a scanner TUI/CLI (`Cargo.toml`: `opencv`, `pdf-writer`, `ratatui`, `crossterm`, `clap`, etc.).
- Flow: scan (`scanner.rs`) -> per-page processing (`ui/pipeline.rs`: rotate + enhance) -> image-only PDF (`pdf.rs`, `pdf-writer` + flate, lossless RGB image XObject per page) -> place into save folder (`output.rs`).
- `src/rotate.rs` already embeds and runs an ONNX model via OpenCV DNN (`models/doc_orientation.onnx`, `include_bytes!`), with provenance/licence recorded in `models/README.md`. This establishes the in-binary ONNX model pattern.
- `src/pdf.rs` is a writer only (builds PDFs from scratch). There is no PDF reading/mutation code.
- `TRUTH.md` currently conflicts with this feature:
  - D8: "No OCR, no text layer. ocrmypdf gave poor results on these documents."
  - §3: "OCR / searchable PDFs" out of scope.
  - D4: "No ... network access of any kind" (relevant to model sourcing; in-binary models satisfy this).

The D8 note is specifically about ocrmypdf; inbox-ocr uses a different stack (PaddleOCR, FR/AR-pinned models, custom overlay). The product decision still needs to be updated deliberately in `TRUTH.md` if this work is pursued.

## Feasibility assessment

Overall: **feasible, but not a small port**. The logic is portable; the risk concentrates in the OCR pipeline and (for existing-PDF mode) safe incremental PDF mutation.

### 1. OCR engine (hard, but bounded)

- The script's value is PaddleOCR with the specific pinned FR/AR detection/recognition models. Reproducing that natively means running those ONNX models in Rust and reimplementing the PP-OCR glue (detection post-processing/box extraction, crop/warp per box, recognition preprocessing, CTC decode with the model's charset dict, per-language pass + merge).
- **Recommended runtime**: `ort` (ONNX Runtime crate) for OCR models, because det/rec have dynamic shapes and need explicit pre/post control. OpenCV DNN is already present and proven for the orientation model, but is the less comfortable fit for the full PP-OCR pipeline. OpenCV remains the right tool for image operations.
- **Models**: embed det + FR rec + AR rec + their charset dicts (and the overlay font) via `include_bytes!`, with provenance/SHA256/licence recorded in `models/README.md` (same pattern as `doc_orientation.onnx`). This satisfies "no network access" and the "ship models inside the binary" preference. Expect a noticeable binary size increase (tens of MB).
- **Quality/parity risk**: the ONNX model files/dicts must match the models the script pins; otherwise recognition quality can drift. This needs validation on real documents.

### 2. Scan-time integration (primary goal, lowest risk)

For "OCR the PDF ScanExpress just produced", the cleanest shape is to **not** mutate a finished PDF at all:

- The pipeline already holds the enhanced page image (`Mat`) in memory before writing the PDF.
- OCR can run on that enhanced image (or a DPI-scaled copy for OCR), producing per-page text lines/boxes.
- `pdf::write` can emit a PDF that contains both the image XObject (as today) and an invisible text layer in the same page content stream.
- This avoids re-rendering the PDF, avoids PDF parsing/mutation, and preserves the current lossless image path.

This is materially simpler than the inbox-ocr "open existing PDF and append" path, while delivering the requested outcome.

### 3. PDF mutation + invisible text layer (medium-hard, main engineering risk)

Needed for inbox-ocr-parity on *existing* PDFs (a subcommand). Two concerns:

- **Incremental append preserving original bytes**: inbox-ocr's core invariant is that the original bytes remain the verbatim prefix and only an overlay/metadata increment is appended; it verifies this. `pdf-writer` cannot read/mutate existing PDFs. A read/mutate library (e.g. `lopdf`) can do incremental saves, but "byte-identical original prefix preserved" must be verified, not assumed. The redo path also relies on truncating to the stored original byte length (or previous `%%EOF`).
- **Overlay construction/merge**: generate invisible text objects (render mode 3) positioned in page coordinates, scaled to box width, using an embedded font with Arabic+Latin coverage. Merge onto pages with the correct cropbox/rotation transform so `/Rotate` is preserved. Stripping an existing invisible OCR layer requires content-stream inspection (drop text-showing ops where text render mode is 3), which is doable but fiddly.

This is feasible, but it should be treated as the riskiest component and validated heavily against real files.

### 4. Arabic/RTL handling (portable, needs care)

- The script's `is_arabic`, `visual_order`, and merge heuristic are small, deterministic, and portable to Rust; they should be ported with equivalent behavior and unit-tested (mixed Arabic/Latin, numeric strings like dates, LTR lines containing Arabic runs).
- The script does *not* perform full Unicode bidi/shaping; it relies on visual-order rewriting plus a font that contains Arabic glyphs (DejaVuSans). Keeping the same approach preserves behavior.
- Correct PDF text extraction/copy (ToUnicode mapping) for Arabic in this visual-order scheme is a validation point; it must be checked against `pdftotext`/viewer selection on real Arabic documents.

### 5. Safety/backup/atomic-replace logic (straightforward)

The inbox-ocr safety model (syncing-file guard, backup + prune, mtime/size race guard, temp-file write + fsync, original-bytes-prefix check, atomic rename, directory fsync, "original untouched on error") is plain systems logic and maps cleanly to Rust. It fits ScanExpress's existing style (careful errors, explicit placement/cleanup in `output.rs`/pipeline).

### 6. Build/deps/footprint

- Already present: OpenCV (heavy, already paid), Rust toolchain, `pdf-writer`/`flate2`.
- Likely additions for native OCR: `ort` (ONNX Runtime) + model/font assets; a PDF read/render/mutate path for existing-PDF mode (`pdfium-render` for rendering pages to images, `lopdf` or equivalent for read/incremental mutation). `pdfium` is a native library to manage.
- Network access remains unnecessary if models/font are embedded (and matches D4).

## Proposed design (how it would look)

### A. Scope/spec update

- Amend `TRUTH.md` to replace/qualify D8 and §3: allow an optional, native, offline OCR text layer (not ocrmypdf), with no network access; keep lossless image embedding unchanged. Record the decision explicitly.

### B. Module shape

- `src/ocr/mod.rs` – OCR entry points (OCR an image/page -> text lines).
- `src/ocr/model.rs` – embedded models/dicts/font, session loading, per-language registry (lazy, reusable).
- `src/ocr/detect.rs` – det preprocess/inference/postprocess -> boxes.
- `src/ocr/recognize.rs` – rec preprocess/inference/CTC decode -> text per box.
- `src/ocr/merge.rs` – IoU merge, Arabic heuristic, line ordering (script-equivalent).
- `src/ocr/overlay.rs` – map image-pixel boxes to PDF text objects (points), including rotation/cropbox transform and invisible-text drawing parameters.
- `src/pdf.rs` (or `src/pdf/`) – extend to write a searchable page (image + invisible text layer) for the scan-time path; keep current image-only behavior available.
- `src/ocr/inplace.rs` – existing-PDF mode only: read/render/OCR/mutate/verify/backup/atomic-swap (inbox-ocr parity).

This follows existing conventions: small focused modules, pure logic testable without hardware, model embedding like `rotate.rs`.

### C. Scan-time data flow (primary)

Current: `read -> rotate -> enhance -> (collect Mats) -> pdf::write -> output::place`.

Proposed (when OCR enabled): `read -> rotate -> enhance -> ocr (per page) -> (collect page image + page text) -> pdf::write_searchable -> output::place`.

- OCR runs on the enhanced in-memory page (no PDF re-render). DPI for OCR can be independent (default 200, as the script).
- Add a progress event (e.g. `Ocred { page }`) consistent with `Rotated/Enhanced`.
- The PDF content per page becomes: draw image (unchanged) + draw invisible text runs. Image embedding remains lossless/Flate, same page sizing rules.
- Gated by config/flag (default off initially) so existing behavior is preserved.

### D. Existing-PDF data flow (inbox-ocr parity)

A subcommand (e.g. `scanexpress ocr ...`) reusing the same OCR core:

1. Read file; apply skip gates (encrypted/signed/already-done/real-text/recently-modified; `--redo` strips prior layer).
2. Render pages via `pdfium-render` at OCR DPI.
3. OCR each rendered page -> lines.
4. Build overlay (invisible text) and append incrementally, preserving original byte prefix; record `/InboxOCR` + `/InboxOCRBase`.
5. Verify (counts/sizes/rotations/marker/render/text probe/original-prefix).
6. Backup, mtime/size guard, atomic replace, dir fsync.

This is where the incremental-mutation invariant must exactly match the script's safety model.

### E. Font/text-layer notes

- Embed DejaVuSans (or an equivalent licensed font with Arabic+Latin coverage) in the binary.
- Emit invisible text (`Tr 3`) with horizontal scaling to fit the OCR box width, positioned in PDF points.
- Use a Type0/Identity-H font + ToUnicode CMap so text is extractable. Confirm the visual-order Arabic output remains searchable/copyable as expected.
- Port the script's box-to-page transform math (cropbox + `/Rotate` mapping) exactly.

### F. Config / CLI surface

- Config (unknown keys preserved, consistent with `config.rs`):
  - `ocr.enabled` (default `false` initially)
  - `ocr.lang` (default `fr,ar`)
  - `ocr.dpi` (default `200`)
  - `ocr.threads` (default sensible CPU count / fixed)
- Scan-time: automatic when enabled; no extra TUI prompt.
- Subcommand for existing PDFs mirrors inbox-ocr flags: files/`--inbox`, `--lang`, `--redo`, `--dpi`, `--threads`, `--backup-dir`, `--keep-days`, `--no-backup`.

### G. Risks and validation

1. **Arabic text-layer correctness** (highest): visual-order + glyph mapping + ToUnicode/copy-paste. Validate against the Python script on the same real PDFs (`pdftotext` output and selection).
2. **Incremental append byte-preservation** (existing-PDF mode): prove original prefix is unchanged and `--redo` restores the original; test rotated/cropboxed/signed/encrypted cases.
3. **Model parity/quality**: ONNX models + dicts must correspond to the pinned PaddleOCR models; compare recognition on representative FR/AR scans.
4. **Binary size/licensing**: record model/font licences and SHAs in `models/README.md`.
5. **Performance**: OCR adds seconds per page; run on CPU with bounded threads, reuse sessions, surface progress in UI/logs.

## Recommended delivery order

1. **Decide/spec**: update `TRUTH.md` (D8/§3) to allow optional native offline OCR; confirm PaddleOCR-on-these-docs is the justification over the old ocrmypdf result.
2. **OCR core**: port merge/Arabic-visual-order/CTC+model wiring with unit tests (pure logic, no PDF).
3. **Scan-time searchable PDF** (primary goal): add per-page OCR in the pipeline and emit image+invisible-text in `pdf.rs`. This delivers "OCR the PDF ScanExpress just produced" with no PDF-mutation.
4. **Existing-PDF subcommand**: add render+incremental-append+verify+backup+atomic-swap (inbox-ocr parity), reusing the core and overlay logic. Treat the incremental/byte-preservation invariant as the gating test.

This order delivers the requested feature at step 3 while isolating the hardest mutation work to step 4.
