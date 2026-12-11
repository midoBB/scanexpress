# 27 — Reading a PDF and appending to it

**Implements:** §16

The writer (`src/pdf.rs`) only builds new files. Standalone OCR must add a text layer to a file without touching its bytes: the script's core safety property.

## Tasks
- Read the structure with `mupdf` (decided: already linked by ticket 26, so no `lopdf` and no second parser; only the last `startxref` is hand-parsed; `src/pdf/update.rs`): page tree, inherited `/Resources`, `/MediaBox`, `/CropBox`, `/Rotate`, trailer, `/Prev` chain, cross-reference streams and object streams.
- Append an **incremental update** after the last `%%EOF`: new objects (via `pdf-writer`), the changed page objects (`/Contents` array with the old stream first, `/Resources` with the font), a cross-reference section with `/Prev`, and a trailer. Writing a classic xref table after a file that has xref streams is allowed; check hybrid files.
- A marker in the `/Info` dictionary: `/ScanExpressOCR` (version and time) and `/ScanExpressOCRBase` (the original byte length).
- `strip(bytes) -> bytes`: truncate to `/ScanExpressOCRBase` (for ticket 31).

## Done when
- Tests: the output starts with the input's exact bytes; `qpdf --check`, `pdfinfo` and `pdftoppm` accept it; page count, sizes and rotations are unchanged; stripping returns the input byte for byte. Cases: classic xref, xref stream, object streams, a file already updated once, `/Contents` as an array and as one stream, inherited resources.
