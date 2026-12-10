# 08 — Lossless PDF writer

**Implements:** §8

## Tasks
- Write a PDF from ordered 8-bit RGB pages with Flate-compressed image XObjects, one page each, page size from pixels and dpi.
- Metadata: Producer, CreationDate only.

## Done when
- Round-trip test: extract the image back (e.g. with `pdfimages` in a test that skips if missing, or by decoding the stream) and compare pixel-for-pixel with the input: identical.
- `pdfimages -list` on output shows `rgb`, 8 bpc, the input size, and the configured dpi.
- The PDF opens in a standard viewer (manual check).
