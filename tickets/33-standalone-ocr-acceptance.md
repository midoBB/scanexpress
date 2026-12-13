# 33 — Standalone OCR acceptance

**Implements:** §16, §15.8

## Tasks
- Fixture test: the scan fixtures as image-only PDFs through `ocr`; the `text.txt` strings found must be at least those of the script's output on the same files (`script.txt`), losses listed and approved, as in §15.8. Rotated and cropped variants too.
- Real-folder trial by the user on a **copy** of the inbox: `ocrdir --dry-run`, then a real run; time per page recorded; a hand check of Arabic selection and search in a viewer; a check that the files open in the user's usual viewers and that Drive/sync picks up the new bytes.
- README: the two commands, the skip reasons, the timer.

## Done when
- The user approves the output on their documents.

## Results so far (2026-12-13)

**Not accepted yet:** the user's approval and hand checks are open.

- Fixture test (`an_image_only_pdf_yields_as_many_strings_as_the_script`): 171 strings found against the script's 165, the same total upright, with `/Rotate` 90, 180 and 270, cropped, and cropped and turned. The script's output is of the upright, uncropped pages only, and every variant is compared with it. Words lie where they do on the plain page. Upright, 9 strings the script finds are lost; the lists name text of private documents, so they are not committed (run the test with `--nocapture`).
- The inbox runs below were made by Claude Code on a copy; they are not the user's trial.
- Copy of the inbox, top level: all skipped as done by `inbox-ocr`. With `--redo`: the marked files were done (a few seconds a page); an invisible layer that is not marked was skipped.
- Same copy with `-r --dry-run`: some files to do and others skipped, including damaged ones (data after the last `%%EOF`) and encrypted ones.
