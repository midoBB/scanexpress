# 14 — Cut-over: remove the Go implementation

**Implements:** §2 D1, D4

## Tasks
- Delete Go sources, `go.mod`, `go.sum`, Go entries in `mise.toml`, Makefile and `.gitignore`.
- Rewrite README for the Rust version: requirements, install, usage, config, what the enhancement and rotation do, no AI section.
- Remove `todo.md` (replaced by `tickets/`).

## Done when
- Repo builds with Rust only; README matches TRUTH.md; a full real scan works from `make install`.
