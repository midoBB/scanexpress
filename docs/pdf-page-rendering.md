# Rendering the pages of an existing PDF (ticket 26)

**Status: proposal, waiting for the user's choice. Updated: the user said the licence does not matter, so `mupdf` was measured (below).** Measured 2026-12-11, 16-core machine, on the 8 fixture `script.pdf` files (§10). Every one is a single page holding one 8-bit RGB Flate image at 300 dpi. No real inbox PDFs were tried (no inbox path is known to the session), and OCR text found per candidate was not compared: that needs the `ocr::Reader` run on each output, left for ticket 33.

## Measured
Times are per page, wall clock, including process start for poppler. pypdfium2 stands in for `pdfium-render` (same library).

| Fixture | pdfium 200 dpi | poppler 200 dpi | pdfium 300 dpi | poppler 300 dpi | MAD poppler vs pdfium @200 |
|---|---|---|---|---|---|
| doc-a | 76 ms | 393 ms | 48 ms | 699 ms | 4.8 |
| document B | 46 ms | 620 ms | 40 ms | 1107 ms | 8.2 |
| doc-c | 33 ms | 393 ms | 30 ms | 649 ms | 2.9 |
| doc-d | 24 ms | 205 ms | 22 ms | 415 ms | 4.2 |
| doc-e | 75 ms | 652 ms | 105 ms | 1041 ms | 2.8 |
| document F | 68 ms | 1423 ms | 81 ms | 2758 ms | 6.1 |
| document G | 77 ms | 1297 ms | 72 ms | 1947 ms | 3.6 |
| doc-h | 26 ms | 468 ms | 32 ms | 703 ms | 2.1 |

- **Direct image read** (the page's one image at its stored pixels): for doc-c and document F it is bit-identical to pdfium at 300 dpi (MAD 0.0). On the others MAD is 1.8 to 6 against pdfium, but those rows are inflated by a 1-pixel size difference between renderers (pdfium rounds some page sizes up), which shifts every row. Decoding Flate with `flate2` (already a dependency) costs a few ms; the timings of `pdfimages` above (0.4 to 2.9 s) are dominated by PNG encoding and are not representative.
- Direct read gives the scanner's pixels with no resampling. A render at 200 dpi resamples a 300 dpi image, and poppler and pdfium resample differently (MAD 2 to 8 between them). Whether that changes recognition is a question for ticket 33's text comparison.
- Not measured: binary size and CI build effort of `pdfium-render`. From its documentation: it loads `libpdfium.so` at run time (a ~6 MB prebuilt library from the pdfium-binaries project, shipped beside the executable or found on the system); static linking is possible but needs a static build of pdfium that is not published prebuilt.

## MuPDF (added after the user waived the AGPL objection)
MuPDF 1.28.6 (PyMuPDF for pixels and time), and the `mupdf` 0.8.0 crate for build effort.

| Fixture | mupdf 200 dpi | mupdf 300 dpi | MAD vs native image @300 | MAD vs pdfium @200 |
|---|---|---|---|---|
| doc-a | 58 ms | 41 ms | 0.0 | 0.3 |
| document B | 68 ms | 55 ms | 0.0 | 0.6 |
| doc-c | 47 ms | 30 ms | 0.0 | 0.2 |
| doc-d | 33 ms | 25 ms | 0.0 | 3.0 |
| doc-e | 104 ms | 79 ms | 0.0 | 3.2 |
| document F | 126 ms | 102 ms | 0.0 | 0.5 |
| document G | 91 ms | 73 ms | 0.0 | 3.3 |
| doc-h | 50 ms | 33 ms | 0.0 | 0.3 |

- At 300 dpi it reproduces the stored pixels exactly on all 8 (poppler and pdfium do not), and at 200 dpi it sits close to pdfium (the larger MADs are the 1-pixel size difference).
- The crate vendors and compiles MuPDF: a 1m38 release build on 6 cores (8 GB cap, clang present), a 9.3 MB binary that renders page 1 of `document F` at 200 dpi in 155 ms (first call). Statically linked: no runtime library, no new system package beyond what `clang` already gives. §14's 187 MB grows by about 9 MB.
- Handles JPX, CCITT, JBIG2, masks and born-digital pages itself, so no fallback and no direct-read code path is needed.

## Options
| Option | Verdict |
|---|---|
| Direct image read | Covers every ScanExpress PDF and most scanner PDFs. No new dependency for Flate (`flate2`) or DCT (`zune-jpeg`/OpenCV `imdecode`, already linked). Must fall back for JPX, CCITT, JBIG2, masks, multi-image pages, non-identity transforms. |
| `pdfium-render` | Fastest and what the script used. Adds a native library to ship and locate. |
| `pdftoppm` subprocess | Nothing to link, poppler is already needed by tests, but 5 to 40 times slower than pdfium and a new runtime dependency, like `scanimage`. Pixels differ from the script's. |
| `mupdf` | Now allowed. Statically linked, ~9 MB, exact pixels at the stored dpi, 30–130 ms per page, handles every page type. |

## Recommendation (revised)
**`mupdf` crate for all pages, no direct-read path and no subprocess.** One code path, nothing to ship at run time, pixels equal the scanner's when rendered at the stored dpi. Cost: AGPL-3.0 applies to the ScanExpress binary (`licenses/` gains MuPDF's), and a C build step of ~1.5 min. Keep the direct image read only if a later measurement shows rendering hurts recognition.

### Earlier recommendation (before MuPDF was allowed)
**Direct image read for pages that are one image; `pdftoppm` for the rest.**
- The fallback is rare (born-digital PDFs are skipped whole by §16.1, so only odd scanner PDFs reach it), so its slowness does not matter, and it avoids shipping a native library or touching §14's single-binary story.
- It adds nothing to `Cargo.toml`; §14 gains one runtime dependency, `poppler-utils`, listed in the README beside `libopencv-dev`. A page that needs the fallback when `pdftoppm` is missing is reported `failed`, not skipped.
- Alternative if the user prefers no runtime dependency: `pdfium-render` as the fallback, adding the crate and a bundled `libpdfium.so`.
- The PDF parsing for the direct read can reuse whatever §16.2 needs for the incremental update (`lopdf` or similar), so the page is read once.
