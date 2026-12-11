# 24 — Auto-rotation limits on the OCR fixtures

**Implements:** §7

## Context
Two documents added in ticket 15 fail the rotation tests:
- document E (tilted Arabic form, much handwriting): left as scanned in all four orientations, confidence 0;
- document F (dense French print): the whole page is right, but one third-of-a-page piece, turned 270°, is read as 180°. A wrong turn is worse than none (§7).

## Tasks
- Restore `expected.toml` for both fixtures (document E: 0; document F: 180, fed upside down) and reproduce.
- Then drop `TURNS` from `scripts/make-detection-ref.py`, which stands in for the two files (ticket 17).
- Find which step vetoes or misleads (axis, cropped view, squeezed view).
- Fix without turning any piece of the other fixtures wrong. If a case cannot be fixed, say so in §7 and agree with the user how the tests treat it.

## Done when
- `cargo test` passes with both `expected.toml` files in place, or §7 records what was accepted instead.
- §7 and §10 are up to date.
