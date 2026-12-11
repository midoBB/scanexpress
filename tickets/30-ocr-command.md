# 30 — `scanexpress ocr FILE...`

**Implements:** §16, §15.4, §15.6

## Tasks
- `clap` subcommands with the bare `scanexpress` still opening the TUI (`Option<Command>`); `ocr` takes files and `--lang fr,ar`, `--redo` (ticket 31). No TUI: plain lines on stdout, one per file (`done`, `skipped: reason`, `failed: error`), then a total; exit code 1 if any file failed, 0 for done or skipped. `scanexpress ocr` does not need `scanimage` (move `check_scanimage` into the scan path).
- Per file: ticket 29's verdict; render each page at 200 dpi (ticket 26); `Reader::read`; ticket 28's layer; ticket 27's append. Reuse the one `Reader` for all files; languages from the config, `--lang` overrides.
- **Verify before the swap**: re-read the output, same page count, sizes and rotations, marker present, original bytes are the prefix, `pdftotext`-style extraction finds text where OCR found lines.
- **Commit** the way the script does: write beside the target (same folder, hidden temp name), fsync, check the original's mtime and size did not change while working (if they did: leave it, "changed while reading"), `rename` over it, fsync the folder. Keep the file's mode. On any error or panic the original is untouched and the temp file is removed (§15.6 in spirit: a file is never lost to OCR).
- Log time and line count per page; never text.
- A page with no text found is not an error.

## Done when
- Tests: the failure cases above leave the input identical; a SIGKILL mid-write leaves the original and no half file under its name.
- A scanned PDF of ScanExpress's own makes `pdftotext` return the `text.txt` strings.
