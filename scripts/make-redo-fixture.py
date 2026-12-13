#!/usr/bin/env python3
"""Make the "inbox-ocr" fixture of the --redo tests (TRUTH.md §16.2, ticket 31).

It runs the real "process" of inbox_ocr.py, with its OCR engine replaced by
fixed lines, on a synthetic one-page image-only PDF, and writes both files to
src/standalone/testdata/. The script was retired with its folder, so give the
path of a copy of its last version. Run it with a Python that has
pypdf==6.19.0 reportlab==5.0.0 pypdfium2==5.6.0 numpy (poppler's pdftotext
must be on the PATH):

    python -I scripts/make-redo-fixture.py /path/to/inbox_ocr.py
"""

import argparse
import importlib.util
import shutil
import sys
import tempfile
import zlib
from pathlib import Path

import numpy

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "src/standalone/testdata"
# Pixels of the page image, at 100 dpi: a 216 x 144 point page.
WIDTH, HEIGHT = 300, 200


def image_pdf() -> bytes:
    """One page that is an image alone: grey bars on white, like lines of print."""
    pixels = numpy.full((HEIGHT, WIDTH, 3), 255, numpy.uint8)
    for top in (40, 90, 140):
        pixels[top : top + 16, 30:270] = 96
    data = zlib.compress(pixels.tobytes(), 9)
    content = b"q 216 0 0 144 0 0 cm /Im0 Do Q"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 216 144] "
        b"/Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>",
        f"<< /Type /XObject /Subtype /Image /Width {WIDTH} /Height {HEIGHT} "
        f"/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode "
        f"/Length {len(data)} >>\nstream\n".encode() + data + b"\nendstream",
        f"<< /Length {len(content)} >>\nstream\n".encode() + content + b"\nendstream",
    ]
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n".encode() + body + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode()
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode()
    out += (
        f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ).encode()
    return bytes(out)


class Engine:
    """What PaddleOCR returns, without PaddleOCR. Boxes are at 200 dpi."""

    def predict(self, _page):
        texts = ["INBOXOLD first line", "INBOXOLD second line"]
        boxes = numpy.array([[60, 80, 540, 112], [60, 180, 540, 212]])
        return iter([{"rec_texts": texts, "rec_boxes": boxes}])


def main() -> None:
    script = Path(sys.argv[1]).resolve()
    spec = importlib.util.spec_from_file_location("inbox_ocr", script)
    inbox_ocr = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(inbox_ocr)
    inbox_ocr.FONT_PATH = str(ROOT / "fonts/DejaVuSans.ttf")

    with tempfile.TemporaryDirectory() as scratch:
        pdf = Path(scratch) / "scan.pdf"
        pdf.write_bytes(image_pdf())
        OUT.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(pdf, OUT / "scan.pdf")
        args = argparse.Namespace(redo=False, dpi=200, no_backup=True)
        print(inbox_ocr.process(pdf, args, lambda _lang: Engine(), ["fr"]))
        shutil.copyfile(pdf, OUT / "inbox-ocr.pdf")


if __name__ == "__main__":
    main()
