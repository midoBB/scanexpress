# 09 — Output naming and placement

**Implements:** §9

## Tasks
- Name `scan_<YYYYMMDD_HHMMSS>.pdf` from scan start time.
- Unique path in the save folder (`_2`, `_3`, …), never overwrite.
- Move with rename, fall back to copy + fsync + delete across filesystems.
- Delete the page folder only after success; on failure keep it and report its path.

## Done when
- Tests: name collision, cross-filesystem fallback (simulate by forcing the copy path), page folder kept on failure.
