# Models

All are embedded in the binary at build time, are by the PaddlePaddle authors,
come unmodified from the official repositories on Hugging Face, and are
Apache-2.0 (`LICENSE-APACHE-2.0.txt`), as declared on each model card.

## doc_orientation.onnx

Document image orientation classifier used by `src/rotate.rs` (TRUTH.md §7).

- Model: PP-LCNet_x1_0_doc_ori.
- Source: <https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx>,
  file `inference.onnx`, revision `7330ab7039123e46af2dc03154b9969aa412c61d`.
- SHA-256: `af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92`

## OCR models

Used by `src/ocr.rs` (TRUTH.md §15.3). Each `.onnx` is the repository's
`inference.onnx`. A recognition model's `.yml` is its `inference.yml`, which holds
its dictionary (`PostProcess.character_dict`).

### PP-OCRv6_medium_det (text detection)

- Source: <https://huggingface.co/PaddlePaddle/PP-OCRv6_medium_det_onnx>,
  revision `61323801669c338b7891481ec7bac61ce31b576a`.
- SHA-256 of `PP-OCRv6_medium_det.onnx`:
  `eb13b44b25bb36f89528b68720af8a61d9cf381176107f465db1757b65d086e1`

### PP-OCRv6_medium_rec (French recognition)

- Source: <https://huggingface.co/PaddlePaddle/PP-OCRv6_medium_rec_onnx>,
  revision `50c7eacafc52fa7bcf4194e8cd08e46f8558504b`.
- SHA-256 of `PP-OCRv6_medium_rec.onnx`:
  `9c09abf0957f7968c7586464b7397b84ad2387a0497a351af40e9acc71b673ba`
- SHA-256 of `PP-OCRv6_medium_rec.yml`:
  `991b700facf5b50a7de193468207d5f4255b538dde0d312ae3b7c7a9b6873129`

### arabic_PP-OCRv5_mobile_rec (Arabic recognition)

- Source: <https://huggingface.co/PaddlePaddle/arabic_PP-OCRv5_mobile_rec_onnx>,
  revision `14aaedcd75825982689ecf5cd64ab33ee083215a`.
- SHA-256 of `arabic_PP-OCRv5_mobile_rec.onnx`:
  `799113ebf267fbe742deb99eb36e8d42c9ddc5291ceacf92add41b4d52a59110`
- SHA-256 of `arabic_PP-OCRv5_mobile_rec.yml`:
  `21368419e6c016c31db55d316d59e11c128e1913e6e6fe10287084710043d3a6`
