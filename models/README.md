# External model bundle

Do not commit model weight files. The Rust backend expects folders named:

- `PP-OCRv6_tiny_det_onnx`
- `PP-OCRv6_tiny_rec_onnx`
- `PP-OCRv6_small_det_onnx`
- `PP-OCRv6_small_rec_onnx`

Each folder must contain the official PaddleX `inference.onnx` and `inference.yml` for that exact PP-OCRv6 variant. The model README metadata reports Apache-2.0. If redistributing model files, include the applicable PaddleOCR/PaddleX license and attribution notices with the model bundle.

For a local development run, PaddleOCR 3.8.0 can download these models into `~/.paddlex/official_models`. Point `TIANRUO_PADDLE_MODELS` at that directory. Production releases should bundle or install a pinned, checksummed model set instead of downloading weights during recognition.
