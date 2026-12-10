# 05 — Page acquisition

**Implements:** §5

## Tasks
- Build the `scanimage` argument lists for simplex and duplex (§5) from device, dpi, colour mode.
- Simplex writes `page_<NNN>.png`; duplex runs `-b` in the sheet folder and renames `out*.png` → `page_<NNN>_A.png` / `_B.png`, returning the **renamed** paths.
- On `open of device` failure: resolve (ticket 04), retry once, persist the new device name.
- Return scanner stderr in errors.

## Done when
- Argument building and duplex renaming are unit-tested (renaming against a temp folder with fake `out1.png`/`out2.png`; returned paths exist).
- One real simplex and one real duplex scan succeed on the DS-740D (manual check, noted in the PR).
