# Models

## doc_orientation.onnx

Document image orientation classifier used by `src/rotate.rs` (TRUTH.md §7).
It is embedded in the binary at build time.

- Model: PP-LCNet_x1_0_doc_ori, by the PaddlePaddle authors.
- Source: <https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx>,
  file `inference.onnx`, revision `7330ab7039123e46af2dc03154b9969aa412c61d`,
  unmodified.
- SHA-256: `af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92`
- Licence: Apache-2.0 (`LICENSE-APACHE-2.0.txt`), as declared on its model card.
