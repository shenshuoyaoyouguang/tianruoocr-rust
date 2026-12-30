# PP-OCRv6 ONNX smoke benchmark

This is a pipeline smoke test, not a release benchmark or an old/new quality comparison.

## Setup

- PaddleOCR 3.8.0 with official PP-OCRv6 ONNX models and ONNX Runtime 1.32.0
- CPU only, Intel Core i5-13600KF host exposing 4 logical CPUs
- Historical full-image measurements used a legacy-repository image at 1718 × 926 pixels. That image is not included in this project; current CI uses the committed synthetic fixture.
- Detection and recognition enabled. Document orientation, document unwarping, and text-line orientation disabled to match the current local OCR flow.
- One warm-up and five measured full-image runs per size. With five samples p95 is the maximum sample.
- Model files were already cached when measured. `pipeline_init_ms` includes pipeline/session initialization, not a clean-machine download.

| Model | p50 | p95 | Pipeline init | Process RSS | Detected text blocks |
|---|---:|---:|---:|---:|---:|
| PP-OCRv6 tiny | 268 ms | 294 ms | 844 ms | 980 MiB | 44 |
| PP-OCRv6 small | 681 ms | 1,757 ms | 761 ms | 1,328 MiB | 37 |
| PP-OCRv6 medium | 2,566 ms | 2,738 ms | 950 ms | 2,074 MiB | 30 |

The historical Python results above used `statistics.median` for p50 and nearest rank for p95. The current Python and Rust benchmarks both use nearest rank for p50 and p95. With five samples the p50 methods agree. For even sample counts the historical median averages the middle pair while nearest rank selects the lower value. Recompute historical p50 from the raw samples before comparing even-sized runs.

A local 480 × 90 pixel crop with two known Chinese text lines was recognized exactly by tiny, small, and medium. Their p50 values were approximately 28 ms, 104 ms, and 464 ms respectively. This one crop is too small to establish general OCR quality.

## Interpretation

Tiny was the fastest candidate on this host and input, followed by small. It also used less memory in the separate-process runs. Medium was substantially slower. The Rust ONNX backend was then measured on the same full image with two inference threads and one warm-up:

| Rust backend | Model load | p50 | p95 |
|---|---:|---:|---:|
| PP-OCRv6 tiny | 45 ms | 203 ms | 245 ms |
| PP-OCRv6 small | 99 ms | 706 ms | 844 ms |

On the 480 × 90 crop, the Rust tiny backend returned the exact two lines with a 20 ms p50 over seven warm runs. This is one crop and one full screenshot, not a representative corpus. These measurements show the Rust/ONNX path can run the current model family locally and that tiny is faster for these samples. They do not prove an improvement over the app's PP-OCRv3 detector / PP-OCRv2 recognizer because the legacy model files are absent and there is no representative labeled corpus.

The official PaddlePaddle CPU engine failed on the first full-image run with a PIR/oneDNN `NotImplementedError` in this environment. The official PP-OCRv6 ONNX models ran through ONNX Runtime, and the Rust ONNX adapter returned the expected crop text. Windows UI, packaging, and mixed-DPI screen capture remain untested.

## Reproduce

```bash
python -m pip install -r tools/requirements-paddle-benchmark.txt
python tools/benchmark_paddleocr.py --size tiny --warmup 1 --runs 5 apps/desktop/tests/fixtures/ocr_sample.png
cargo run --release -p tianruo-paddle-ocr --features benchmark --example benchmark -- ~/.paddlex/official_models apps/desktop/tests/fixtures/ocr_sample.png tiny 1 7
```
