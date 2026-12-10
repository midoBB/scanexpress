# 13 — Release CI

**Implements:** §14

## Tasks
- Replace the Go workflow: on tag, build one release binary for `x86_64-unknown-linux-gnu` on an Ubuntu x64 runner with OpenCV installed. No ARM, no musl (TRUTH.md §14).
- Name the asset `scanexpress-<tag>-linux-x86_64`.
- PR workflow: fmt, clippy, test (fixture tests skip).
- Ship the orientation model file with the release if it is not embedded (ticket 07).

## Done when
- A test tag produces the x86_64 binary, and it runs `--version` on a machine with the documented runtime packages.
