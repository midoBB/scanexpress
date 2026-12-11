#!/usr/bin/env python3
"""Write PaddleOCR's line recognition for every fixture (TRUTH.md §10, §15.4).

Needs det_input.png and det_boxes.txt (scripts/make-detection-ref.py). For each
fixture folder it reads the page's boxes, in their file order, crops and reads
them as the PaddleX OCR pipeline does (batches of 6, widest last), and writes:

  rec_crops.txt  one "width height" per box: the crop given to the recogniser
                 (0 0 for a crop PaddleX drops)
  rec_fr.txt     one string per box, as French (empty for a dropped crop)
  rec_ar.txt     likewise as Arabic, in reading order (python-bidi's get_display)
  rec_crop_NNN.png  the crops, for comparing pixels

Run it with the Python of an environment holding PaddleOCR 3.7.0, the models
already downloaded:

    ~/inbox-ocr/.venv/bin/python -I scripts/make-recognition-ref.py
"""

import os
from pathlib import Path

os.environ.setdefault("PADDLE_PDX_DISABLE_MODEL_SOURCE_CHECK", "True")

import cv2
import numpy as np
from paddleocr import PaddleOCR

MODELS = {"fr": "PP-OCRv6_medium_rec", "ar": "arabic_PP-OCRv5_mobile_rec"}


def engine(rec: str):
    return PaddleOCR(
        text_detection_model_name="PP-OCRv6_medium_det",
        text_recognition_model_name=rec,
        device="cpu",
        cpu_threads=6,
        use_doc_orientation_classify=False,
        use_doc_unwarping=False,
        use_textline_orientation=False,
    )


def pipeline_of(ocr):
    pipeline = ocr.paddlex_pipeline
    return getattr(pipeline, "_pipeline", pipeline)


def read_boxes(path: Path):
    lines = [l for l in path.read_text().splitlines() if l]
    return [np.array([int(v) for v in l.split()], dtype=np.int32).reshape(4, 2) for l in lines]


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    fixtures = Path(os.environ.get("SCANEXPRESS_FIXTURES") or root / "fixtures/private")
    pipelines = {lang: pipeline_of(engine(model)) for lang, model in MODELS.items()}
    for folder in sorted(f for f in fixtures.iterdir() if (f / "det_boxes.txt").is_file()):
        page = cv2.imread(str(folder / "det_input.png"), cv2.IMREAD_COLOR)
        polys = read_boxes(folder / "det_boxes.txt")
        pipeline = pipelines["fr"]
        crops = list(pipeline._crop_by_polys(page, polys))
        kept = [i for i, c in enumerate(crops) if c.size > 0 and c.shape[0] > 0 and c.shape[1] > 0]
        for old in folder.glob("rec_crop_*.png"):
            old.unlink()
        sizes = ["0 0"] * len(crops)
        for i in kept:
            sizes[i] = f"{crops[i].shape[1]} {crops[i].shape[0]}"
            cv2.imwrite(str(folder / f"rec_crop_{i:03d}.png"), crops[i])
        (folder / "rec_crops.txt").write_text("".join(s + "\n" for s in sizes))
        # As the pipeline does: narrowest first, then the model's batches of 6.
        order = sorted(kept, key=lambda i: crops[i].shape[1] / float(crops[i].shape[0]))
        for lang, pipe in pipelines.items():
            texts = [""] * len(crops)
            results = pipe.text_rec_model([crops[i] for i in order])
            for i, res in zip(order, results):
                texts[i] = res["rec_text"].replace("\n", " ")
            (folder / f"rec_{lang}.txt").write_text("".join(t + "\n" for t in texts))
        print(f"{folder.name}: {len(kept)} of {len(crops)} crops")


if __name__ == "__main__":
    main()
