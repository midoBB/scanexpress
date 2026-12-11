# Licences of what is linked into the binary

The release publishes these beside the binary. The embedded models have their
own record in `models/README.md` (`models.md` among the release files).

| Component | Licence | Files |
|---|---|---|
| ONNX Runtime 1.31.0, linked statically | MIT; its own third-party code under the licences in the notices | `onnxruntime-LICENSE.txt`, `onnxruntime-ThirdPartyNotices.txt` |
| `ort` and `ort-sys` 2.0.0-rc.15, the Rust bindings | MIT OR Apache-2.0; used under MIT | `ort-LICENSE-MIT.txt` |
| MuPDF 1.28.6 (vendored and linked statically by `mupdf-sys` 0.8.0), and the `mupdf` 0.8.0 bindings | AGPL-3.0: the whole binary is AGPL-3.0 when it is distributed (ticket 26, accepted by the user) | `mupdf-COPYING.txt` |
| DejaVu Sans, embedded whole in every PDF with a text layer | Bitstream Vera licence (DejaVu changes are public domain) | `DejaVu-LICENSE.txt` |

The DejaVu licence is from the `fonts-dejavu-core` package, and `fonts/DejaVuSans.ttf` is its font, unmodified.
The ONNX Runtime files are copied unmodified from tag `v1.31.0` of
<https://github.com/microsoft/onnxruntime>, and `ort`'s from the crate. The
library itself is a build by `ort`'s authors, which `ort-sys` downloads at build
time and checks against a hash it carries.

The MuPDF file is `COPYING` from `mupdf-sys`'s vendored source.

When `ort` or `mupdf` is upgraded, replace these with those of the new versions.
