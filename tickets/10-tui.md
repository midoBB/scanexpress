# 10 — Terminal UI flow

**Implements:** §4

## Tasks
- `ratatui` state machine with the steps in §4: scanner list, save folder input, page count, simplex/duplex, per-page wait/scan/process, building PDF, done/error.
- Per-page status: scanned → rotated (show angle, or "unsure, left as is") → enhanced.
- Processing of page N may run in a background thread while the user feeds page N+1; PDF waits for all pages; order preserved.
- Esc/Ctrl+C quit everywhere; the terminal is always restored, including on panic.

## Done when
- State transitions unit-tested without a terminal (key events in, state out), covering the paths of §4.
- Manual end-to-end run: 2-sheet duplex scan produces a correct, upright, enhanced PDF.
