# 23 — Retire inbox-ocr

**Implements:** §15.1

Everything here is on the user's machine, outside this repository.

## Tasks
- Remove `inbox-ocr` from the machine's setup and disable `inbox-ocr.path`, `.timer` and `.service`.
- Delete `~/inbox-ocr/`.
- Ask the user before deleting the saved originals in `~/.local/state/inbox-ocr/`.

## Done when
- No `inbox-ocr` unit remains, and a new scan in the save folder keeps ScanExpress's own text layer.
