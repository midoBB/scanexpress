# 02 — Configuration

**Implements:** §12

## Tasks
- Read/write `~/.config/scanexpress/config.yaml` with the keys in §12.
- Existing files written by the Go version must load unchanged.
- Preserve unknown keys (e.g. `llm.*`) on save; never write defaults.
- "Valid saved config" = device, title and save folder set, save folder exists.

## Done when
- Unit tests: load the current real-world shape, round-trip with unknown keys, defaults (images folder = `~/.cache/scanexpress`, resolution = 300), validity rule.
