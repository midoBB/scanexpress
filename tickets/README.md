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
