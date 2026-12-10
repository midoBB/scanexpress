#!/usr/bin/env bash
# Make one test fixture (TRUTH.md §10) from a scanner PDF: raw.png is the
# scanned image, v2_ref.png the reference recipe of §6.4 applied to it.
# It does not write expected.toml, which is about rotation (ticket 07).
set -euo pipefail

if [[ $# -ne 2 ]]; then
    echo "usage: $0 <scanner.pdf> <name>" >&2
    exit 2
fi
pdf=$1
name=$2

root=$(cd "$(dirname "$0")/.." && pwd)
dir=${SCANEXPRESS_FIXTURES:-$root/fixtures/private}/$name

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

pdfimages -png -f 1 -l 1 "$pdf" "$work/page"
images=("$work"/page-*.png)
if [[ ${#images[@]} -ne 1 || ! -f ${images[0]} ]]; then
    echo "$pdf: the first page does not hold exactly one image" >&2
    exit 1
fi
mv "${images[0]}" "$work/raw.png"

size=$(magick identify -format '%wx%h' "$work/raw.png")
magick "$work/raw.png" -resize 4% -morphology Dilate Disk:20 -blur 0x8 -resize "$size!" "$work/bg.png"
magick "$work/raw.png" "$work/bg.png" -compose Divide_Src -composite \
    -level 10%,92% -modulate 100,135 -unsharp 0x1+0.6+0.02 "$work/v2_ref.png"

mkdir -p "$dir"
mv "$work/raw.png" "$work/v2_ref.png" "$dir/"
echo "$dir"
