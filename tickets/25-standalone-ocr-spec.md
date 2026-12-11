# 25 — Spec: standalone OCR (`ocr`, `ocrdir`)

**Implements:** D8, §3, §15.1 (reverses them in part)

Decided 2026-12-11: OCR of existing PDFs comes back. §3 and §15.1 ruled it out, and ticket 23 deletes `inbox-ocr`, whose automatic OCR of the inbox goes with it. The user wants both commands: `scanexpress ocr FILE...` and `scanexpress ocrdir DIR`.

## Tasks
- TRUTH.md: drop "OCR of PDFs that already exist" from §3; rewrite the last paragraph of §15.1; new §16 "Standalone OCR" written from tickets 26–32 once their decisions are settled; add the two commands to §4 and §12 as needed.
- Settle with the user, one line each in §16 (recommendation in brackets):
  - Which PDFs are skipped, and why each is (see ticket 29).
  - Backup copy of the original: none, since the original bytes stay as the prefix of the file and `--redo` truncates back to them (inbox-ocr kept a copy for 30 days).
  - `ocr.enabled: false` stops only the scan flow; the two commands always run when typed.
  - `ocrdir` is one run, not a watcher: a systemd timer calls it (replaces `inbox-ocr.path`/`.timer`).
  - Not recursive unless `-r`.
  - Pages are read as they are rendered: no §6 enhancement and no §7 rotation (a sideways page gets poor text, as §15.4 says).
- `docs/inbox-ocr-integration.md`: mark the sections on the existing-PDF mode as superseded by §16.
- Tickets 11 and 23: note the subcommands and the timer.

## Done when
- TRUTH.md has no sentence that contradicts the commands, and the user has approved §16.
