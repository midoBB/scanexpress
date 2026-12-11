# 23 — Retire inbox-ocr

**Implements:** §15.1, §16

Depends on 33 as well as 22: the inbox is still OCRed by `inbox-ocr` until `ocrdir` has replaced it.

Everything here is on the user's machine, outside this repository.

## Tasks
- Remove `inbox-ocr` from the machine's setup and disable `inbox-ocr.path`, `.timer` and `.service`.
- Add a user timer that runs `scanexpress ocrdir` (the unit from ticket 32's README) in its place.
- Delete `~/inbox-ocr/`.
- Ask the user before deleting the saved originals in `~/.local/state/inbox-ocr/`.

## Done when
- No `inbox-ocr` unit remains, and a new scan in the save folder keeps ScanExpress's own text layer, and a PDF dropped in the folder by other means is OCRed by the timer.
