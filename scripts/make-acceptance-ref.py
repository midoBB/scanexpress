#!/usr/bin/env python3
"""Write what the inbox-ocr script's text layer yields for every fixture (TRUTH.md §10, §15.8).

For each fixture folder holding v2_ref.png and text.txt it makes a PDF of the
page upright (lossless, at 300 dpi, the image alone), runs the script on a copy
of it, and writes script.txt: what `pdftotext` gives for the result. The script
is run on copies in a scratch folder, never in the inbox, and with --no-backup,
so that nothing of the user's is touched. Run it with the Python of the script's
environment:

    ~/inbox-ocr/.venv/bin/python -I scripts/make-acceptance-ref.py

The turn each fixture needs is the one of scripts/make-detection-ref.py.
"""

import os
import re
import shutil
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

import cv2

SCRIPT = Path.home() / "inbox-ocr/inbox_ocr.py"
DPI = 300

# Fixtures with no expected.toml yet (ticket 24): the clockwise turn each needs.
TURNS = {"doc-e": 0, "doc-f": 180}
ROTATIONS = {
    0: None,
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


def image_pdf(page) -> bytes:
    """One page that is the image alone, deflated, so that nothing is lost."""
    height, width = page.shape[:2]
    rgb = cv2.cvtColor(page, cv2.COLOR_BGR2RGB)
    pixels = zlib.compress(rgb.tobytes(), 9)
    w, h = width * 72 / DPI, height * 72 / DPI
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.4f} {h:.4f}] "
        f"/Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>".encode(),
        f"<< /Type /XObject /Subtype /Image /Width {width} /Height {height} "
        f"/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode "
        f"/Length {len(pixels)} >>\nstream\n".encode() + pixels + b"\nendstream",
    ]
    content = f"q {w:.4f} 0 0 {h:.4f} 0 0 cm /Im0 Do Q".encode()
    objects.append(
        f"<< /Length {len(content)} >>\nstream\n".encode() + content + b"\nendstream"
    )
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


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    fixtures = Path(os.environ.get("SCANEXPRESS_FIXTURES") or root / "fixtures/private")
    folders = sorted(
        f for f in fixtures.iterdir() if (f / "v2_ref.png").is_file() and (f / "text.txt").is_file()
    )
    scratch = Path(tempfile.mkdtemp(prefix="acceptance-"))
    try:
        run(folders, scratch)
    finally:
        shutil.rmtree(scratch, ignore_errors=True)


def run(folders: list, scratch: Path) -> None:
    for folder in folders:
        page = cv2.imread(str(folder / "v2_ref.png"), cv2.IMREAD_COLOR)
        rotation = ROTATIONS[turn(folder)]
        if rotation is not None:
            page = cv2.rotate(page, rotation)
        pdf = scratch / f"{folder.name}.pdf"
        pdf.write_bytes(image_pdf(page))
        subprocess.run(
            [sys.executable, str(SCRIPT), "--no-backup", "--threads", "6", str(pdf)],
            check=True,
        )
        text = subprocess.run(
            ["pdftotext", str(pdf), "-"], check=True, capture_output=True
        ).stdout
        (folder / "script.pdf").write_bytes(pdf.read_bytes())
        (folder / "script.txt").write_bytes(text)
        print(f"{folder.name}: {len(text.decode().splitlines())} lines")


if __name__ == "__main__":
    main()
