# 04 — Scanner discovery and device re-resolution

**Implements:** §5 (device re-resolution), §4 steps 2 and 4

## Tasks
- Check `scanimage` is on PATH.
- Parse `scanimage -L` lines like:
  ```
  device `brother5:bus1;dev4' is a Brother DS-740D USB scanner
  ```
- `resolve_device(saved_device, saved_title)`: exact device match → it; else title match, narrowed by driver prefix (text before `:`) when several; 1 → it, 0 / many → error suggesting `--select`.

## Done when
- Parsing tested on captured `-L` output (several devices, no devices, missing title).
- Resolution logic tested with a fake device list (moved port, two identical models, none).
