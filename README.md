# ScanExpress

A simple and efficient document scanning utility written in Go with a terminal user interface.

## Overview

ScanExpress is a command-line application that provides a convenient way to control document scanners, scan multiple pages, and automatically generate PDF documents from the scanned images. It uses the `scanimage` utility under the hood and provides a friendly TUI (Terminal User Interface) built with [Bubble Tea](https://github.com/charmbracelet/bubbletea).

## Features

- Auto-detect available scanners
- Save scanner configuration for future use
- Simple TUI for selecting scanners and configuring scan options
- Support for scanning multiple pages
- Support for duplex (double-sided) scanning
- Automatic PDF generation from scanned images
- Optional AI-suggested file names (Gemini free tier) using your own glossary
- Auto-deskew and auto document size detection

## Demo

## Requirements

- `scanimage` (SANE backend) for scanner access
- `img2pdf` for PDF generation

## Rust rewrite (in progress)

ScanExpress is being rewritten in Rust; the specification is in `TRUTH.md`. The
Rust binary does not scan anything yet, so use the Go version (below) for real work.

Build prerequisites (Linux x86_64):

- Rust stable, pinned in `mise.toml` (`mise install`)
- OpenCV 4 development package
- clang and libclang, used to generate the OpenCV bindings

```bash
sudo apt install libopencv-dev clang libclang-dev
make build    # target/release/scanexpress
make test
make install  # replaces an installed Go binary
```

### Running a release binary

The release binary is for Ubuntu 26.04 on x86_64. It needs the OpenCV 4.10
libraries, and `scanimage` to scan:

```bash
sudo apt install libopencv-core410 libopencv-imgproc410 libopencv-imgcodecs410 libopencv-dnn410 sane-utils
chmod +x scanexpress-<tag>-linux-x86_64
./scanexpress-<tag>-linux-x86_64 --version
```

The enhancement is checked against ImageMagick 7 output on private scans, which
are never committed. To make a fixture from a scanner PDF (needs `pdfimages` and
`magick`), then compare, with side-by-side images written to the temp folder:

```bash
scripts/make-fixture.sh scan.pdf doc-c   # into fixtures/private/doc-c/
cargo test --release reference -- --nocapture
```

## Installation

### From Source

Build and install the Go application to `$HOME/.local/bin` (default) or a custom path:

```bash
git clone https://github.com/midoBB/scanexpress.git
cd scanexpress
make go-build
# Install to default location
make go-install
# Install to a custom location
make go-install INSTALL_PATH=/path/to/install
```

### From Binary

Download the latest release from the [releases page](https://github.com/midoBB/scanexpress/releases).

## Usage

Run the application:

```bash
./scanexpress
```

### Command-line Options

- `-s, --select`: Force scanner selection even if one is already configured
- `-n, --no-ai`: Skip AI file naming and keep the `scan_<timestamp>.pdf` name, even when an API key is set

### Configuration

The application stores configuration in `~/.config/scanexpress/config.yaml`. This includes:

- Previously selected scanner
- Default save folder
- Optional folder for the page images

```yaml
scanner:
  device: brother5:bus1;dev4
  title: Brother DS-740D USB scanner
save:
  folder: /home/user/scans
# Folder that holds the page images until the PDF is built.
# Defaults to ~/.cache/scanexpress when omitted.
images:
  folder: /var/tmp/scanexpress
```

The page images are written to a timestamped `scan_<YYYYMMDD_HHMMSS>` folder
inside the images folder and are deleted once the PDF has been generated, so
the cache folder is the default place for them. The finished PDF always ends up
in the save folder. Point `images.folder` elsewhere when you want the images on
another disk, or to keep them for inspection.

### Automatic file naming (optional)

After the last page is scanned, ScanExpress can ask Google's Gemini (the free
`gemini-flash-lite-latest` model) to propose a file name from the first page, such
as `2025-01-10_quittance_controle-annuel_acme.pdf`. You can edit the proposal
before the PDF is built; Esc keeps the `scan_<timestamp>.pdf` name. The PDF also
gets a title, keywords and a one-line summary as metadata.

1. Get a free API key from [Google AI Studio](https://aistudio.google.com/apikey).
2. Provide it with the `GEMINI_API_KEY` environment variable, or in the config:

```yaml
llm:
  api_key: your-key
  model: gemini-flash-lite-latest # optional
```

Without a key the step is skipped and nothing changes. Only the first page,
downscaled, is sent. Note that on Google's free tier prompts may be used to
improve their products. If the request fails, the scan name is kept and the
completion screen says why; details are in
`~/.local/state/scanexpress/scanexpress.log`.

The date in the name is always the document's own, never the scan date. When it
is doubtful the confirmation screen asks you to check it, and when none is
readable the name starts with `0000-00-00` for you to fill in.

Names are built as `YYYY-MM-DD_<type>_<subject>_<issuer>[_<person>].pdf`, in
lowercase French without accents. To give the model context, edit
`~/.config/scanexpress/glossary.md` (created on first use). It is sent as-is,
capped at 8 KB, and holds your people (canonical names and spelling variants),
the closed list of document types, and issuer aliases.

## Workflow

1. Select a scanner from the list of available devices
2. Choose a folder to save scanned documents
3. Enter the number of pages to scan
4. Select scan mode (single-sided or duplex)
5. Follow the prompts to scan documents
6. A PDF will be automatically generated when scanning is complete

## Todo / Roadmap

- Better input for duplex/single page scans
- Add a progress bar
- Add the option to customize the DPI and other scan parameters in the TUI or in the config file
