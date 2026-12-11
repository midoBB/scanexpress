# 21 — OCR in the scan flow

**Implements:** §4, §12, §13, §15.6, §15.7

## Tasks
- Once the app calls the runtime, remove what stood in for that (ticket 16): the `#[used]` statics and `allow(dead_code)` attributes in `src/ocr.rs`, and their sentence in §14.
- OCR each page after enhancement; progress event and TUI status.
- Config keys `ocr.enabled`, `ocr.languages`; log time and line count, never text.
- Failure policy of §15.6.

## Done when
- Tests: forced OCR error and panic still place an image-only PDF.
- Manual 2-sheet duplex scan gives a searchable PDF; time per page recorded.
