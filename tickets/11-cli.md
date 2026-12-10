# 11 — Command line

**Implements:** §4 steps 1–3

## Tasks
- `clap`: `-s/--select`, `--version`, `--help`. No `--no-ai`.
- Dependency check (`scanimage`) before the TUI starts.
- Print saved scanner / folders when skipping selection.

## Done when
- `--help` lists only the flags above; missing `scanimage` gives a clear message and non-zero exit (tested with an empty PATH).
