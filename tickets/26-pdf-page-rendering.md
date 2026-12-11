# 26 — Rendering the pages of an existing PDF

**Implements:** §16 (ticket 25)

The OCR runtime (`ocr::Reader::read`) takes an image of the page and a dpi. An existing PDF has to be turned into those images. Like ticket 15, this is a decision with the user before any code lands (memory: native OCR wanted, discuss tech first).

## Options to measure
| Option | For | Against |
|---|---|---|
| Read the page's one image straight from the PDF (a page that is a single image XObject, as ScanExpress's and most scanner PDFs are) | no renderer, exact pixels | must decode Flate, DCT, JPX, CCITT, JBIG2 and masks; anything else falls through |
| `pdfium-render` | what the script used (pypdfium2); handles everything | native library to ship; static linking is awkward |
| `pdftoppm` (poppler) subprocess | nothing to link; poppler is already needed by the tests | a runtime dependency, like `scanimage`; a process per page |
| `mupdf` crate | fast | AGPL: no |

## Tasks
- Render the fixtures' PDFs (§10, including `script.pdf`) and a few real inbox PDFs at 200 dpi with each candidate; compare with pypdfium2's pixels (mean absolute difference) and text found, time, binary size, build effort on CI.
- Recommend one; the likely shape is the direct image read for pages that are one image, and a renderer for the rest. Write it into `docs/` or §16.

## Decision
`mupdf` crate for every page (user, 2026-12-11). See `docs/pdf-page-rendering.md`, §14 and §16.

## Done when
- The user has chosen; §16 names the renderer and `Cargo.toml`/§14 list what it adds.
