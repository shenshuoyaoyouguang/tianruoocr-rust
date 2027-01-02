# Repository Guidelines

## Project Structure

This repository is a Rust 2024 Cargo workspace. `apps/desktop` contains the Windows desktop application and its UI. `crates/` contains reusable OCR, image, translation, platform, and evaluation libraries. Rust unit tests live beside source modules, with integration tests under crate `tests/` directories. `tools/` holds Python model/benchmark utilities and Windows scripts for CI, packaging, and smoke tests. `models/` contains the model manifest and instructions. `docs/` and `benchmarks/` contain project guidance and recorded results. Model weights are fetched separately and should not be committed.

## Build, Test, and Development

Run these from the repository root:

- `cargo fmt --all -- --check` checks Rust formatting.
- `cargo clippy --workspace --all-targets --locked -- -D warnings` runs lint checks with warnings treated as errors.
- `cargo test --workspace --locked` runs the headless Rust test suite.
- `cargo build --workspace --release --locked` builds all workspace packages in release mode.
- `python -m unittest discover -s tools` runs the Python tooling tests.
- `cargo run -p tianruo-desktop` launches the desktop app. OCR runtime setup may be needed first; see `tools/ci/setup-onnxruntime.ps1`.

Real-model tests and interactive desktop smoke checks need downloaded OCR models and a suitable Windows environment. Follow the corresponding workflows in `.github/workflows/`.

## Coding Style and Testing

Use `rustfmt` defaults and the workspace’s existing Rust patterns. Name Rust modules and functions in `snake_case`, types in `UpperCamelCase`, and constants in `SCREAMING_SNAKE_CASE`. Keep changes focused in the owning crate and add or update tests for behavior changes. Rust tests use descriptive `#[test]` names; Python tooling tests use `unittest` classes and `test_*` methods. Run the relevant focused test first, then the workspace checks above.

## Commits and Pull Requests

Recent history uses Conventional Commit-style subjects, often with a scope, such as `fix(integration): ...`, `feat(integration): ...`, and `docs: ...`. Use a concise imperative subject that identifies the change. Pull requests should summarize behavior and motivation, list validation commands and results, link related issues when applicable, and include screenshots for visible UI changes. Call out any model, Windows-runtime, or manual smoke-test requirements that were not exercised.

## Configuration and Sensitive Data

Do not commit credentials, local runtime binaries, or downloaded model weights. Keep provider secrets in the application’s supported secret-storage flow and avoid including real credentials in tests or logs.
