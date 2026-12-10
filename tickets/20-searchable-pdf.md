# 20 — Invisible text layer in the PDF writer

**Implements:** §8, §15.5

## Tasks
- Embed DejaVuSans (Type0, Identity-H, ToUnicode); take advance widths from the font (e.g. `ttf-parser`).
- `pdf::write` takes optional lines per page.

## Done when
- `pdftotext` returns French, Arabic and dates in reading order from hand-made lines.
- Rendered pages are pixel-identical with and without the layer; image tests of ticket 08 still pass.