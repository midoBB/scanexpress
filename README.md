# ScanExpress

Scan documents from the terminal into one PDF each, at the best image quality
the scanner and processing can give. File size is not a goal.

ScanExpress is built around the Brother DS-740D, a sheet-fed scanner, and its
`brother5` SANE driver. Other scanners are untested, and the scan options are
that driver's.

Each page is turned upright, its paper whitened and its ink sharpened, and then
stored losslessly in the PDF. Everything runs on your machine: there is no
network access. Each page also gets an invisible text layer, French and
Arabic, read by OCR on your machine (see [Text layer](#text-layer)).

## Requirements

- Linux on x86_64, on a CPU with AVX2 (ONNX Runtime needs it)
- `scanimage` (package `sane-utils`)
- Brother's `brscan5` driver for the DS-740D
- OpenCV 4

To build from source, also:

- Rust stable, pinned in `mise.toml` (`mise install`)
- clang and libclang, used to generate the OpenCV and MuPDF bindings (MuPDF itself is compiled from source and linked in)
- network access on the first build: a prebuilt ONNX Runtime is downloaded from
  `cdn.pyke.io`, checked and cached in `~/.cache/ort.pyke.io`. It is linked into
  the binary, so it adds nothing to install at run time

```bash
sudo apt install sane-utils libopencv-dev clang libclang-dev
```

## Installation

### From source

```bash
git clone https://github.com/midoBB/scanexpress.git
cd scanexpress
make install                                # into ~/.local/bin
make install INSTALL_PATH=/path/to/install  # or elsewhere
```

### Release binary

The binary on the [releases page](https://github.com/midoBB/scanexpress/releases)
is for Ubuntu 26.04 on x86_64. Releases up to v1.1.0 are an older version that
these instructions do not cover; build from source until a newer one is out.

The binary needs the OpenCV 4.10 libraries, and `scanimage` to scan:

```bash
sudo apt install libopencv-core410 libopencv-imgproc410 libopencv-imgcodecs410 libopencv-dnn410 sane-utils
chmod +x scanexpress-<tag>-linux-x86_64
./scanexpress-<tag>-linux-x86_64 --version
```

## Usage

```bash
scanexpress            # scan one document
scanexpress --select   # choose the scanner and save folder again
```

`-s` is short for `--select`; `--help` and `--version` do what they say.

1. On the first run, or with `--select`, pick a scanner and a save folder. The
   folder is created if it does not exist. Later runs reuse both, and ask
   again if the folder is gone.
2. Enter the number of sheets (default 1). ↑, `k` or `p` add one; ↓, `j` or
   `n` take one away.
3. Answer whether to scan both sides (`y`/`n`, then Enter).
4. Put each sheet in the scanner and press Enter.
5. The PDF is built after the last sheet, and its path is shown.

Esc or Ctrl+C quits at any prompt.

Feed sheets straight: the scanner's deskew does not straighten a sheet fed well
off, and the end of the page can be lost.

If the scanner was replugged and now has another device name, ScanExpress looks
it up by its model name, retries, and saves the new name. If it cannot tell
which scanner to use, run with `--select`.

## Text layer for existing PDFs

```bash
scanexpress ocr FILE...          # these files
scanexpress ocrdir [DIR]         # every PDF in DIR (default: the save folder)
```

Both add the invisible text layer in place and need no scanner. Each file gives
one line (`done`, `skipped:` with the reason, or `failed:` with the error), then
a total; the exit status is 1 if any file failed. `--lang fr,ar` sets the
languages, and `--redo` replaces a layer that ScanExpress or inbox-ocr added.

`ocrdir` reads the files named `*.pdf` in one folder. `-r` adds its subfolders,
except hidden ones; symbolic links are skipped.
`--dry-run` lists what it would do and writes nothing. Only one run happens at a
time: a second one says so and exits.

### Skipped files

A skipped file is left as it is, and its line says why:

| Reason | Meaning |
|---|---|
| `hidden file (name starts with a dot)` | |
| `a symbolic link` | `ocrdir` only |
| `modified in the last 30 seconds, may still be syncing` | run again later |
| `cannot be read` | |
| `not a PDF` | |
| `damaged PDF` | |
| `encrypted` | |
| `digitally signed, an update would void the signature` | also a form with an empty signature field |
| `already done by ScanExpress` | `--redo` reads it again |
| `already done by inbox-ocr` | `--redo` reads it again |
| `already has text (not an image-only scan)` | born-digital; one such page skips the whole file |
| `already has an invisible text layer (not marked by ScanExpress or inbox-ocr)` | another tool's OCR, or a ScanExpress scan, which gets its layer as it is made |
| `changed while reading` | something else wrote to the file meanwhile |

`--redo` leaves a file alone when it cannot get the original back safely:

| Reason | Meaning |
|---|---|
| `cannot redo: the original bytes do not match the layer's record` | |
| `cannot redo: its layer predates the record of the original` | |
| `cannot redo: changed after its text layer was added` | for example, saved again by a viewer |
| `cannot redo: the original cannot be recovered` | |

### Running it from a timer

These user units take the place of `inbox-ocr`. Disable its `.path` and
`.timer` first: the two do not know of each other. Put the new ones in
`~/.config/systemd/user/`; `ExecStart` is where `make install` puts the binary.

`scanexpress-ocrdir.service`:

```ini
[Unit]
Description=Add text layers to the PDFs in the save folder

[Service]
Type=oneshot
ExecStart=%h/.local/bin/scanexpress ocrdir
Nice=10
CPUQuota=300%
```

`scanexpress-ocrdir.timer`:

```ini
[Unit]
Description=Run scanexpress ocrdir every five minutes

[Timer]
OnCalendar=*:0/5
Persistent=true

[Install]
WantedBy=timers.target
```

```bash
systemctl --user daemon-reload
systemctl --user enable --now scanexpress-ocrdir.timer
journalctl --user -u scanexpress-ocrdir   # what each run did
```

User timers run only while you are logged in, unless you turn on
`loginctl enable-linger`.

A path unit is not enough on its own: it fires as soon as a file appears, the
30-second rule skips that file, and nothing fires again.

## Output

The PDF is named `scan_<YYYYMMDD_HHMMSS>.pdf`, after the time the scan started,
and goes into the save folder. An existing file is never overwritten: `_2`,
`_3` and so on are added instead.

It has one page per scanned side, in scan order, at the size of the sheet. The
images are 8-bit colour with lossless (Flate) compression and are never
resampled. The one lossy step is out of reach: the DS-740D sends colour pages to
the computer as JPEG.

## Configuration

`~/.config/scanexpress/config.yaml`:

```yaml
scanner:
  device: brother5:bus2;dev2
  title: Brother DS-740D USB scanner
save:
  folder: /home/user/scans
images:
  folder: /var/tmp/scanexpress   # optional, default ~/.cache/scanexpress
scan:
  resolution: 300                # optional, in dpi, default 300
ocr:
  enabled: true                  # optional, default true; false for no text layer
  languages: [fr, ar]            # optional, in order of preference
```

`scanner` and `save` are written for you. Config files from earlier versions
still work; keys that are no longer used are ignored and kept.

At 600 dpi a sheet takes nearly twice as long to scan, for very little visible
gain.

Page images are written to a `scan_<YYYYMMDD_HHMMSS>` folder inside the images
folder, which is deleted once the PDF is safely in the save folder. If anything
fails, it is kept and you are told where it is.

The log is at `~/.local/state/scanexpress/scanexpress.log`.

## Image processing

### Rotation

A page fed sideways or upside down is turned upright, in exact 90° steps. The
direction of the text lines is checked, and a small orientation model built
into the binary says which way is up. The page is turned only when these agree
with enough confidence; otherwise it is left as scanned, which the progress list
and the log say. A wrong turn is worse than none.

The model is PP-LCNet_x1_0_doc_ori (Apache-2.0); see
[`models/README.md`](models/README.md).

### Enhancement

Every page gets the same treatment, with nothing to configure. The paper's
shade and tint are estimated and divided out, so it comes out white, and then
contrast, colour saturation and sharpness are raised. Coloured backgrounds,
security patterns, form borders, logos, stamps, signatures and handwriting are
meant to stay.

Two limitations:

- A fold that crosses a large coloured area stays visible as a darker band.
- Very faint pencil may lighten.

### Text layer

Each page is read after it is enhanced, and the text is laid over the page
image, invisible, so the PDF can be searched and selected. The image itself is
unchanged. It reads French and Arabic with PaddleOCR models built into the
binary, on 6 CPU threads, with no network access. Expect several seconds per
page. Handwriting and typewriter print read poorly, and numbers inside Arabic
lines are often missing.

If reading fails, the PDF is written without a text layer, you are told, and the
scan is kept. Set `ocr.enabled: false` to turn it off.

## Development

[`TRUTH.md`](TRUTH.md) is the specification, and the work is split into
[`tickets/`](tickets/).

```bash
make build   # target/release/scanexpress
make test
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
```

The PDF tests need `poppler-utils`.

The models are built into the binary, so compiling it takes a few gigabytes of
memory. If memory is short, run fewer compilers at once, for example with
`CARGO_BUILD_JOBS=2`.

The enhancement is checked against ImageMagick 7 output on private scans, which
are never committed. To make a fixture from a scanner PDF (needs `pdfimages` and
`magick`), then compare, with side-by-side images written to the temp folder:

```bash
scripts/make-fixture.sh scan.pdf doc-c   # into fixtures/private/doc-c/
cargo test --release reference -- --nocapture
```

## License

See [`LICENSE.md`](LICENSE.md). The binary also holds ONNX Runtime and some
models, under their own licences: [`licenses/`](licenses/README.md) and
[`models/`](models/README.md).
