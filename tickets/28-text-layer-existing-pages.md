# 28 — Text layer on an existing page

**Implements:** §15.5, §16

Ticket 20 writes the layer while it writes the page. Here the page already exists, with its own size, crop box and rotation.

## Tasks
- Split what ticket 20 built so both paths use it: the font objects (DejaVuSans, Type0, ToUnicode), the text-run content stream, `visual_order`.
- Map a line's box from the OCR image (pixels, upright, of the page as rendered) to the page's own coordinates: crop box origin, `/Rotate` 0/90/180/270, `/UserUnit`; the rotation of the page is kept. Port the script's transform and prove it.
- Wrap the new stream in `q … Q` and a known graphics state, so the page's own transform at the end of its content cannot move the text.

## Done when
- Tests on one fixture page built four times (`/Rotate` 0, 90, 180, 270) and once with a crop box off the origin: `pdftotext -bbox` puts each word inside its printed word's box, to within a few points.
- The scan-time output of ticket 20 is unchanged byte for byte.
