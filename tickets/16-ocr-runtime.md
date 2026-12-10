# 16 — Inference runtime and embedded models

**Implements:** D9, §14, §15.2, §15.3
## Tasks
- Add `ort`, pinned exactly (rerun the §15.2 load test on the pinned version, which was measured on rc.10); lazy, reused sessions with bounded threads.
- Embed models and dictionaries; record provenance in `models/README.md`.
- Release CI: build with ONNX Runtime, publish the new licences, keep the clean-image start check. Check ONNX Runtime and `ort` licences.

## Done when
- A test runs each model on a blank input and checks the output shape and class count.
- CI and the release build pass; the README lists any new build requirement; §14 records binary size.
