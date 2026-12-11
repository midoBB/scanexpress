# 33 — Standalone OCR acceptance

**Implements:** §16, §15.8

## Tasks
- Fixture test: the scan fixtures as image-only PDFs through `ocr`; the `text.txt` strings found must be at least those of the script's output on the same files (`script.txt`), losses listed and approved, as in §15.8. Rotated and cropped variants too.
- Real-folder trial by the user on a **copy** of the inbox: `ocrdir --dry-run`, then a real run; time per page recorded; a hand check of Arabic selection and search in a viewer; a check that the files open in the user's usual viewers and that Drive/sync picks up the new bytes.
- README: the two commands, the skip reasons, the timer.

## Done when
- The user approves the output on their documents.
