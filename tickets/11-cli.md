# 11 — Command line

**Implements:** §4 steps 1–3

## Tasks
- `clap`: `-s/--select`, `--version`, `--help`. No `--no-ai`.
- Dependency check (`scanimage`) before the TUI starts.
- Later (§16, tickets 30 and 32): the subcommands `ocr` and `ocrdir` join the bare command, which still opens the TUI. `scanimage` is checked only on the scan path; `ocrdir` is what the user timer that replaces `inbox-ocr` runs.
- Print saved scanner / folders when skipping selection.

## Done when
- `--help` lists only the flags above; missing `scanimage` gives a clear message and non-zero exit (tested with an empty PATH).
