# External PP-OCRv6 models

[manifest.toml](manifest.toml) pins the PaddlePaddle Hugging Face repository, commit and SHA-256 of each runtime file. The revisions come from the official PaddleX download metadata. The original ONNX files matched the cached LFS SHA-256 values and the YAML files matched the Git blob IDs at those revisions.

Choose `small` (default), `tiny` or `medium`. For both the `det` and `rec` entries of that size, download `inference.onnx` and `inference.yml` from `<source>/resolve/<revision>/<filename>`. Preserve the original bytes and use the repository name as the folder name. Keep weights outside Git.

```text
models/
  PP-OCRv6_small_det_onnx/
    inference.onnx
    inference.yml
  PP-OCRv6_small_rec_onnx/
    inference.onnx
    inference.yml
```

From the Rust workspace, verify the selected pair with Python 3.11+ before starting the app. Omit `--size small` to check all three pairs. The verifier reads only local files and exits with a nonzero status on a missing file or mismatch.

```powershell
$env:TIANRUO_PADDLE_MODELS = "C:\Tianruo\models"
$env:TIANRUO_OCR_MODEL = "small"
python tools/verify_models.py $env:TIANRUO_PADDLE_MODELS --size small
```

Windows CI builds and tests the app but does not publish a release package. Follow the build and staging commands in [package-runtime.ps1](../tools/package-runtime.ps1), then use [verify_models.py](../tools/verify_models.py) below to add models to the same directory.

The six upstream model cards declare [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0). When redistributing weights, include the license text, preserve applicable PaddleOCR/PaddleX attribution and NOTICE files, and document changes to the models.

## Stage a release with models

Run from the Rust workspace in a Git checkout with Python 3.11+ and Git on PATH. Supply the Apache-2.0 license text and a reviewed attribution file containing applicable upstream notices and any changes, both in UTF-8. The packager checks that both files contain text. Review their completeness and redistribution rights before publication.

```powershell
python tools/verify_models.py $env:TIANRUO_PADDLE_MODELS --size small `
  --package target/tianruo-win-x64 --license C:\Tianruo\licenses\LICENSE `
  --notice C:\Tianruo\licenses\NOTICE
```

This creates `target/tianruo-win-x64/models/` beside the executable. It includes the selected model folders, `LICENSE`, `NOTICE`, the full pinned `manifest.toml` and `SHA256SUMS` covering every packaged file except the report itself. Omit `--size` to ship all three pairs. The recognizer dictionary is embedded in `inference.yml`, so changing it fails the SHA-256 check.

Packaging rejects tracked ONNX and Paddle weights in the project checkout and an existing destination `models/`. It verifies the staged copies before publishing the directory. Use a fresh staging directory for each release.
