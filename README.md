# Tianruo OCR Rust rewrite

This workspace is the additive replacement for the legacy WinForms app. Keep the original project and user configuration intact while the Rust app is built and validated.

For a detailed stateless-agent handoff covering architecture, validation, benchmark limits, Windows-only gaps, and next work, read [`HANDOFF.md`](HANDOFF.md).

## Target

- Windows 10/11 desktop
- Local CPU OCR in the first release, with an adapter boundary for a later GPU backend
- Capture → OCR → edit/copy as the first user flow
- Speed measured independently from model quality

## Architecture direction

A single-process Rust app uses `eframe/egui` for the UI. A Windows platform module owns region capture, global hotkey, tray, and clipboard operations. UI commands send owned image buffers to a dedicated OCR worker. OCR returns typed blocks and text with a capture generation ID so stale results cannot replace the newest capture.

PaddleOCR 3.8.0 / PP-OCRv6 small and medium are candidates. First validate model export and CPU ONNX Runtime execution. Keep an inference adapter boundary so the official Paddle Inference C++ route remains available if PP-OCRv6 ONNX is incompatible or fails the quality gate.

## Validation boundary

This repository does not include the existing OCR weights or a representative labeled screenshot corpus. The evaluator is ready for CER/WER and latency statistics, but quality non-regression remains unproven until those assets are available. Windows UI, native capture, hotkey, tray, IME, and packaging still require a live Windows 10/11 test.

## Current prototype

The desktop app accepts PNG/JPEG files by drag-and-drop, provides Windows screen-region selection, and runs PP-OCRv6 on a bounded OCR worker. Model files are external and are not stored in Git. Point `TIANRUO_PADDLE_MODELS` at a directory containing matching detector and recognizer folders (`PP-OCRv6_<size>_det_onnx` and `PP-OCRv6_<size>_rec_onnx`) with the official `inference.onnx` and `inference.yml` files. `TIANRUO_OCR_MODEL` selects `tiny`, `small` (default), or `medium`.

```bash
TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" TIANRUO_OCR_MODEL=small cargo run --release -p tianruo-desktop
```

On Windows, the desktop, benchmark and tests require the x64 CPU ONNX Runtime (1.31 or newer). Set `ORT_DYLIB_PATH` to the full path of `onnxruntime.dll`, or place the DLL beside the executable. If it is missing or incompatible, replace it at that path and click **重试加载模型**. Both Windows workflows use [the same verified 1.31.0 download](tools/ci/setup-onnxruntime.ps1).

The capture shortcut defaults to `Ctrl+Shift+F4`. Set `TIANRUO_OCR_HOTKEY` to another shortcut or `disabled`. Escape alone is reserved for cancelling selection. If another app owns Escape, capture reports the conflict instead of opening an overlay that cannot receive it.

## Official-model regression

Run the opt-in official-model test with the model files and fixture configured. Regular workspace tests skip it.

```bash
TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" \
TIANRUO_OCR_FIXTURE="$PWD/apps/desktop/tests/fixtures/ocr_sample.png" \
  cargo test -p tianruo-paddle-ocr --test official --locked -- --ignored
```

When `TIANRUO_TEXTLINE_ORIENTATION_MODEL` is set, the test also checks 180° text-line correction. Local CPU smoke data and limits are in [the benchmark notes](benchmarks/ppocrv6-linux-smoke.md).

## Testing and CI

- **Headless tests** (`cargo test --workspace --locked`): logic unit tests, `egui_kittest` UI tests that drive the real `eframe::App` (drop, edit, copy, error states, stale-result filtering), and capture selection/crop tests. These run on any machine without a display.
- **Opt-in desktop model tests** (`cargo test -p tianruo-desktop --locked -- --ignored`): ignore saved settings. Set `TIANRUO_PADDLE_MODELS` to the model root, `TIANRUO_OCR_MODEL` to `small`, and `TIANRUO_OCR_FIXTURE` to the absolute path of `apps/desktop/tests/fixtures/ocr_sample.png`.
- **Benchmark tests** (`cargo test -p tianruo-paddle-ocr --locked --features benchmark --example benchmark`): check arguments and JSON output. The benchmark uses the desktop PNG/JPEG decoder before starting the timer.
- **Model fetch**: `pwsh tools/ci/fetch-paddlex-models.ps1 [-Destination <dir>]` downloads the official PP-OCRv6 small ONNX detector/recognizer from PaddleX BOS, verifies pinned SHA-256 archives and installs the `PP-OCRv6_small_{det,rec}_onnx` layout. Weights are never committed.
- **`.github/workflows/ci.yml`** (hosted `windows-latest`): fmt, clippy (`-D warnings`), headless tests, release build, plus a real-model job that runs the ignored tests and a benchmark smoke on the fixture.
- **`.github/workflows/desktop-smoke.yml`** (self-hosted, `workflow_dispatch` / weekly): runs the whole suite on one persistent interactive Windows machine and then `tools/smoke/desktop-smoke.ps1`, which checks missing-model startup errors, model-ready state, drag-and-drop OCR, clipboard copy, `Ctrl+Shift+F4` overlay + Esc, drag-selection OCR alignment and close-to-tray through UI Automation. Runner labels: `self-hosted`, `windows`, `x64`, `tianruo-desktop`; it must run interactively (not as a service) on an unlocked desktop, single monitor at 100% scaling (other layouts report the selection step as SKIP). Tray menu clicks, IME behaviour and multi-monitor mixed-DPI capture remain manual checks.
