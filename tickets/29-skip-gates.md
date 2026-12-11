# 29 — Which PDFs to leave alone

**Implements:** §16

`ocrdir` will meet every PDF in the folder: other people's, signed, scans that were OCRed by `inbox-ocr` for months. Writing into the wrong one does damage, so each gate has a test and a message that says why.

## Tasks
`inspect(path) -> Verdict`, no OCR and no writing. Skipped, with the reason named:
- not a PDF, damaged, or unreadable;
- encrypted;
- digitally signed (`/AcroForm` `/SigFlags`, signature fields): an update would void the signature;
- already done by ScanExpress (`/ScanExpressOCR`);
- already done by `inbox-ocr` (`/InboxOCR`): treated as done, so the first `ocrdir` run does not redo a whole archive; `--redo` replaces it (ticket 31);
- has real text (text drawn in a mode other than 3 on any page): a born-digital PDF. A page-by-page rule for mixed files is decided here: [recommend skipping the file];
- modified in the last 30 s (a file still being synced); dotfiles.

## Done when
- A fixture PDF per reason gives that reason, and a plain scan gives "go". The messages are in the log, never any text from the document.
