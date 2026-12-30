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

Run the opt-in official-model comparison using `TIANRUO_PADDLE_MODELS` and `TIANRUO_OCR_FIXTURE` before `cargo test -p tianruo-paddle-ocr --test official`. Local CPU smoke data and limits are in `benchmarks/ppocrv6-linux-smoke.md`.
