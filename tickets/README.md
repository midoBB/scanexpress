# Tickets — Rust rewrite

Spec: [TRUTH.md](../TRUTH.md). Do them roughly in order; 06, 07 and 08 can run in parallel once 01 is done.

| # | Ticket | Depends on |
|---|--------|-----------|
| 01 | [Rust project skeleton](01-rust-skeleton.md) | — |
| 02 | [Configuration](02-config.md) | 01 |
| 03 | [Logging](03-logging.md) | 01 |
| 04 | [Scanner discovery and device re-resolution](04-scanner-discovery.md) | 01 |
| 05 | [Page acquisition](05-page-acquisition.md) | 04 |
| 06 | [V2 enhancement in OpenCV](06-enhance-v2.md) | 01 |
| 07 | [Auto-rotation to upright](07-auto-rotate.md) | 01 |
| 08 | [Lossless PDF writer](08-pdf-writer.md) | 01 |
| 09 | [Output naming and placement](09-output-placement.md) | 01 |
| 10 | [Terminal UI flow](10-tui.md) | 02–09 |
| 11 | [Command line](11-cli.md) | 10 |
| 12 | [Scanner settings for best quality](12-scanner-quality.md) | 05, 06 |
| 13 | [Release CI](13-release-ci.md) | 01, 07 |
| 14 | [Cut-over: remove Go](14-cutover.md) | all |

## OCR text layer

Spec: [TRUTH.md §15](../TRUTH.md#15-ocr-text-layer). 19 can run alongside 15–18.

| # | Ticket | Depends on |
|---|--------|-----------|
| 15 | [OCR fixtures and model choice](15-ocr-model-choice.md) | — |
| 16 | [Inference runtime and embedded models](16-ocr-runtime.md) | 15 |
| 17 | [Text detection](17-ocr-detection.md) | 16 |
| 18 | [Line recognition](18-ocr-recognition.md) | 17 |
| 19 | [Language merge and Arabic visual order](19-ocr-merge-arabic.md) | — |
| 20 | [Invisible text layer in the PDF writer](20-searchable-pdf.md) | 19 |
| 21 | [OCR in the scan flow](21-ocr-pipeline.md) | 18, 20 |
| 22 | [Parity acceptance](22-ocr-acceptance.md) | 21 |
| 23 | [Retire inbox-ocr](23-retire-inbox-ocr.md) | 22 |
| 24 | [Auto-rotation limits on the OCR fixtures](24-rotation-limits.md) | — |
