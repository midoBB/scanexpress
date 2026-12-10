# 12 — Scanner settings for best quality

**Implements:** §5 (resolution, colour mode), §2 D6

## Tasks
- With the DS-740D connected, capture `scanimage -d <dev> -A` and save it (without the device id) under `docs/`.
- Find the exact colour-mode option for 24-bit colour and any gamma/brightness/contrast options; record what the driver supports (max optical dpi, colour depth).
- Scan the same document at 300 and 600 dpi; compare V2 output for readability of fine print, handwriting and stamps, and scan time per sheet.
- Update TRUTH.md §5 with the chosen default resolution and mode.

## Done when
- TRUTH.md §5 states the default dpi and colour mode, with the comparison noted.
