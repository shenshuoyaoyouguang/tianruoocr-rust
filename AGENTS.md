# AGENTS.md · 天若 OCR Rust 桌面端

本文件是 Codex / 其它编码代理在本仓库工作的入口约定。开始任何任务前先读本文件，再读任务自身的 prompt 与它点名的契约文件。

## 项目一句话

Windows 10/11 本地 OCR 桌面应用：`eframe/egui 0.38.1` 前端 + Rust 工作区 + CPU ONNX Runtime，PP-OCRv6 tiny/small/medium（默认 small）。旧 C# WinForms 项目是行为基线与回退来源，**本仓库不修改它**。

## 工作区地图

| 路径 | 职责 |
|---|---|
| `apps/desktop/` | 桌面 UI（`main.rs` 状态与流程编排）、`editor.rs`、`settings.rs`、`legacy_config.rs`、`capture.rs`、`shell.rs`、`image_load.rs` |
| `crates/core/` | 图像校验、OCR 类型、`OcrWorker`（latest-only，generation 单调递增） |
| `crates/onnx/` | `ort` CPU session 封装；Windows 走 `load-dynamic` + `api-31`，DLL 由 `ORT_DYLIB_PATH` 或 exe 旁提供 |
| `crates/paddle-ocr/` | 预处理、DB 检测后处理、裁剪、CTC 解码 |
| `crates/windows-platform/` | GDI 虚拟桌面捕获、全屏框选、DPI helper（Per-Monitor V2） |
| `crates/evaluator/` | CER / WER / 延迟统计（与 UI 无关） |
| `docs/ui-design/` | `UI_DESIGN.md`（规范）、`preview.html`（高保真稿）、`UI_REDESIGN_TASKS.md`（任务拆解） |
| `docs/codex/` | 并行开发调度提示词、契约、合并闸门 |
| `models/`、`tools/`、`benchmarks/` | 模型清单/脚本、CI 与打包脚本、基准记录；**模型权重不入库** |

## 常用命令（仓库根目录）

```bash
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --release --locked
cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked

# 需要模型与 ONNX Runtime 的 opt-in 测试（默认 ignored，普通绿灯不代表真模型可推理）
TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" \
TIANRUO_OCR_MODEL=small \
TIANRUO_OCR_FIXTURE="$PWD/apps/desktop/tests/fixtures/ocr_sample.png" \
  cargo test -p tianruo-paddle-ocr --test official --locked -- --ignored

cargo run --release -p tianruo-desktop   # 需要 ORT_DYLIB_PATH 与模型目录
```

- 桌面 UI 用例位于 `apps/desktop/src/main.rs` 测试段、`ui_tests.rs` 与各模块 `#[cfg(test)]`；`test_support.rs` 集中维护公共辅助代码，用 `Harness::builder().allow_missing_glyphs().build_eframe(...)` 驱动真实 `eframe::App`。
- 断言优先走可见文案 / AccessKit 标签；纯图标按钮必须同时提供 `widget_info`（无障碍名）与 Tooltip。
- Linux 容器里没有 `onnxruntime.dll` 属正常；Windows-only 代码用 `cargo check --target x86_64-pc-windows-msvc` 保证编译，真实 GUI/框选/托盘需 Windows 实机按 `HANDOFF.md` 验收并写明「未在本机验证」。

## 硬性规则

1. **不改变 OCR 业务语义**：`OcrWorker` 的 generation 单调递增与 latest-only 语义、`ImageInput` 的 stride/长度校验、`OcrOptions::validate()` 规则不得放宽；过期结果不得覆盖最新文本。
2. **不写魔法色值/字号**：UI 颜色、字体、圆角、间距、阴影一律取自 `apps/desktop/src/theme.rs`（主题建立后此规则对新增代码生效）。
3. **测试与实现同 PR**：没有测试的新行为视为未完成；禁止通过删除/放宽既有断言让测试变绿（文案改名须按契约同步更新全部引用处并在报告中列出）。
4. **不新增依赖**，除非任务明确授权并更新 `Cargo.lock`（当前只有 T10 允许改依赖清单/锁文件）。
5. **不提交**：`target/`、模型权重、`__pycache__`、临时截图、`.workbuddy/`、`docs/ui-design/_shots/`、任何密钥或本机绝对路径配置。
6. **不越界修改**：并行开发时只改任务「允许写入」的文件；需要改公共契约或别人的文件时，在报告中提出 `CONTRACT_CHANGE_REQUEST`，由主代理裁决。
7. **文档同步**：涉及用户可见行为/启动参数的改动，同步更新 `README.md` / `HANDOFF.md` 对应段落；公共 API 写 rustdoc。

## 并行开发

多子代理调度协议见 `docs/codex/ORCHESTRATOR.md`；接口契约见 `docs/codex/CONTRACTS.md`；合并前检查见 `docs/codex/MERGE_GATE.md`；子任务提示词在 `docs/codex/tasks/`。**只执行被指派的那一个任务文件**，不要顺手做别的子任务。
