# 32 — `scanexpress ocrdir DIR`

**Implements:** §16

The replacement for `inbox-ocr --inbox` and its systemd units: one pass over a folder, safe to run from a timer.

## Tasks
- `ocrdir DIR` (default: the configured save folder): every `*.pdf` directly inside, sorted by name; `-r` goes into subfolders. Skips dotfiles and the hidden temp files of ticket 30. Same flags and per-file lines as `ocr`, plus `--dry-run` (lists go / skipped, with reasons, writes nothing).
- One run at a time: `flock` on a lock file under `~/.local/state/scanexpress/`; a second run says so and exits 0.
- A file that fails does not stop the others; failed files are named in the total and exit code 1.
- The ONNX models load once per run, and not at all when nothing needs OCR.
- Meets files in the middle of a sync: ticket 29's 30 s rule plus the mtime guard of ticket 30. Never follows symlinks out of the folder.
- Document, in the README, the user unit and timer that replace `inbox-ocr` (`OnCalendar`/path unit, `Nice=`, `CPUQuota=`); the machine setup change itself is ticket 23.

## Done when
- Tests: a temp folder with one plain scan, one signed, one already done, one with real text, one dotfile and one text file gives the right line for each and OCRs only the scan; a second run changes nothing (idempotent); two concurrent runs do not both write.
