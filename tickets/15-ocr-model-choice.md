# 15 — OCR fixtures and model choice

**Implements:** §10, §15.3, §15.8

## Tasks
- Look in `~/.local/state/inbox-ocr/originals/` for pre-OCR originals to use as fixtures. Copy them to `fixtures/private/` only, never into git.
- Add at least one Arabic and one mixed French/Arabic fixture; write `text.txt` for each.
- With a throwaway script in the existing `inbox-ocr` environment, compare the detection and French models of §15.3 on the fixtures.
- Judge on quality only: found strings, errors on amounts and dates, missed lines. Note time per page for information.
- Check whether a better Arabic model than the script's has an official release.
- Check that `ort` loads and runs the chosen models.

## Done when
- §15.3 names the three models with the results table.
