# 18 — Line recognition

**Implements:** §15.4 steps 4–5

## Tasks
- Perspective crop, resize to height 48, run, greedy CTC with the model's dictionary.
- Reorder the Arabic model's output into reading order (§15.4 step 5).
- Match PaddleOCR's crop rules (padding, tall boxes); read them from the installed PaddleX source.

## Done when
- CTC unit tests (repeats, blanks, space).
- Same crops give the same strings as PaddleOCR on the fixtures, differences listed and explained.
