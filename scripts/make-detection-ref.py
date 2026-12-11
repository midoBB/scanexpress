#!/usr/bin/env python3
"""Write PaddleOCR's text boxes for every fixture (TRUTH.md §10, §15.4).

For each fixture folder it writes det_input.png (v2_ref.png upright and at
200 dpi) and det_boxes.txt (one box per line, "x y" for each of its four
corners, in det_input.png's pixels). Run it with the Python of an environment
holding PaddleOCR 3.7.0, the PP-OCRv6_medium_det model already downloaded:

    ~/inbox-ocr/.venv/bin/python -I scripts/make-detection-ref.py
"""

import os
import re
import sys
from pathlib import Path

os.environ.setdefault("PADDLE_PDX_DISABLE_MODEL_SOURCE_CHECK", "True")

import cv2
from paddleocr import PaddleOCR

# Fixtures with no expected.toml yet (ticket 24): the clockwise turn each needs.
TURNS = {"doc-e": 0, "doc-f": 180}
ROTATIONS = {
    90: cv2.ROTATE_90_CLOCKWISE,
    180: cv2.ROTATE_180,
    270: cv2.ROTATE_90_COUNTERCLOCKWISE,
}


def turn(folder: Path) -> int:
    expected = folder / "expected.toml"
    if expected.is_file():
        return int(re.search(r"(?m)^\s*rotation\s*=\s*(\d+)", expected.read_text())[1])
    if folder.name not in TURNS:
        sys.exit(f"{folder}: no expected.toml, and no turn in TURNS")
    return TURNS[folder.name]


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    fixtures = Path(os.environ.get("SCANEXPRESS_FIXTURES") or root / "fixtures/private")
    ocr = PaddleOCR(
        text_detection_model_name="PP-OCRv6_medium_det",
        text_recognition_model_name="PP-OCRv6_medium_rec",
        device="cpu",
        cpu_threads=6,
        use_doc_orientation_classify=False,
        use_doc_unwarping=False,
        use_textline_orientation=False,
    )
    pipeline = ocr.paddlex_pipeline
    pipeline = getattr(pipeline, "_pipeline", pipeline)
    params = pipeline.get_text_det_params()
    print(f"settings: {params}, {vars(pipeline.text_det_model.post_op)}")

    for folder in sorted(f for f in fixtures.iterdir() if (f / "v2_ref.png").is_file()):
        page = cv2.imread(str(folder / "v2_ref.png"), cv2.IMREAD_COLOR)
        if (degrees := turn(folder)) != 0:
            page = cv2.rotate(page, ROTATIONS[degrees])
        # The fixtures are 300 dpi scans.
        page = cv2.resize(page, None, fx=2 / 3, fy=2 / 3, interpolation=cv2.INTER_AREA)
        quads = next(iter(pipeline.text_det_model([page], **params)))["dt_polys"]
        cv2.imwrite(str(folder / "det_input.png"), page)
        (folder / "det_boxes.txt").write_text(
            "".join(" ".join(str(int(v)) for v in quad.flatten()) + "\n" for quad in quads)
        )
        print(f"{folder.name}: {len(quads)} boxes")


if __name__ == "__main__":
    main()
