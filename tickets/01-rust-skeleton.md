# 01 — Rust project skeleton

**Implements:** §2 D1, §14

## Goal
An empty-but-buildable Rust binary `scanexpress` next to the Go code, with tooling that every later ticket relies on.

## Tasks
- `cargo new` at the repo root (single crate is fine; modules: `config`, `log`, `scanner`, `enhance`, `rotate`, `pdf`, `output`, `ui`).
- Add Rust to `mise.toml`; keep Go there until ticket 14.
- Dependencies: `opencv` (only the modules needed: core, imgproc, imgcodecs, dnn), `clap`, `ratatui` + `crossterm`, `serde` + `serde_yaml`, `directories`/XDG, `tracing`, `pdf-writer`, `flate2`, `anyhow`/`thiserror`.
- `.gitignore`: `target/`, `fixtures/private/`.
- Makefile targets `build`, `test`, `install` for the Rust binary.
- README: build prerequisites (OpenCV 4 dev package, clang/libclang).

## Done when
- `cargo build`, `cargo test`, `cargo clippy -D warnings`, `cargo fmt --check` pass on this machine with system OpenCV installed.
- A trivial test loads and saves a PNG through OpenCV.
