# 下一位 AI 的项目交接说明

最后更新日期：2026-12-31

## 先读什么

1. 本文件。它记录当前重写的目标、证据、约束和未完成项。
2. `README.md`。它说明 Rust 工作区运行方法和模型路径。
3. `benchmarks/ppocrv6-linux-smoke.md`。它记录本机测试配置和实际测量结果。
4. `crates/core/src/lib.rs`、`crates/core/src/worker.rs`、`crates/paddle-ocr/src/lib.rs`、`apps/desktop/src/main.rs`。这些是跨模块边界和主业务路径。

不要假设上下文中还有此前对话记忆。当前唯一工作目标是在 Windows 10/11 上重写本地 OCR 桌面核心，CPU 首发，GPU 后续。项目代码位于新建的 `rust/`，旧 C# 项目仍保留在仓库根目录。

此前的 `.omx/` 计划文件属于本地工具状态，不作为本次提交的交接依赖。此文件和 `rust/README.md` 是下一个 AI 的持久上下文入口。

## 当前状态

- 当前分支为 `master`。开始此次工作前 HEAD 为 `1aa4d93 修复 OCR 截图残影问题（一行文字显示多行）`。
- Rust 重写已加入本地 OCR 编辑流程、拖入 PNG/JPEG、Windows 虚拟桌面截图框选、剪贴板、Ctrl+Shift+F4、托盘显示/隐藏/退出和关闭到托盘。
- 旧项目文件没有修改。`OcrLib/`、`OcrLiteLib/`、`tianruoocr-master/`、根 `README.md` 仍保持原样。
- 没有提交前，Git 状态只应显示 `?? rust/`。如果还有其他变更，先检查是否是用户工作，严禁顺手丢弃。
- 模型权重没有放进仓库。此前使用官方 PaddleOCR 下载到用户目录 `~/.paddlex/official_models` 的模型做测试。
- 用户已在 Windows 实机验收，除截图区域选择交互外其余项目通过。选区现已改为桌面物理像素上的鼠标拖框并直接返回框内图像，本轮修改仍需 Windows 实机复测，尤其是混合 DPI 多屏。

## 为什么这样设计

旧主程序是 .NET Framework 4.7.2 x64 WinForms，`FmMain.cs` 混合 UI、截图、OCR 分派、翻译和配置。根 README 标注旧 Paddle 模型组合为 PP-OCRv3 detector + PP-OCRv2 recognizer。两个 OCR 类库使用 ONNX Runtime 1.6 和 Emgu CV。

本次会话已收敛的产品决策如下。

- 支持 Windows 10/11，不要求保留 Windows 7 或 .NET Framework。
- 首期聚焦本地 OCR 核心，不迁移云端 OCR、云翻译、表格 OCR、二维码/条码等较大边缘功能。
- CPU 是首发后端。NVIDIA GPU 留作后续扩展。
- 速度优先，但目标质量不应低于旧实现。没有旧模型权重和有标注样本时，不能宣称此质量目标已达成。
- 默认选择 PP-OCRv6 small，在速度和上游模型质量之间取折中。tiny 可通过环境变量显式选择，medium 也能运行，但延迟明显更高。

桌面框架用 `eframe/egui`，本机系统功能隔离在 Windows 平台 crate。OCR 请求是带尺寸、stride、像素格式和参数的 owned image buffer，结果带 generation。这样 UI 不依赖 ONNX 细节，过期截图的返回值不会覆盖新请求。

## 文件地图

```text
rust/
  Cargo.toml                    workspace
  Cargo.lock                   所有 Rust 依赖锁定
  README.md                    构建运行概览
  HANDOFF.md                   本交接文档
  apps/desktop/                eframe 桌面 UI、文件拖放、截图选择、托盘和热键
  crates/core/                 图像校验、OCR 类型、参数校验、latest-only worker
  crates/evaluator/            CER、WER、p50/p95/max
  crates/onnx/                 ort CPU ONNX session wrapper 和 probe 示例
  crates/paddle-ocr/           PP-OCRv6 preprocessing、DB 检测后处理、crop、CTC decoder
  crates/windows-platform/     GDI 虚拟桌面捕获、DPI helper、屏幕区域裁剪
  models/README.md             外置模型目录约定和许可说明
  benchmarks/                  基准结果和重现说明
  tools/benchmark_paddleocr.py PaddleOCR 3.8 官方 ONNX pipeline 基准工具
```

### 重要接口

- `tianruo_core::ImageInput` 要求非零宽高、足够 stride 和精确 `stride × height` bytes。图像边界应继续执行校验。
- `OcrOptions` 是 PP-OCRv6 detector 配置。参数由 `validate()` 检查。
- `OcrBackend` 接收 `OcrRequest`，结果必须回显 generation。
- `OcrWorker` 只保留最新待处理任务，旧任务结果会被丢弃。`Drop` 是非阻塞的，显式 `shutdown` 才会 join。
- `PaddleOcr::load(root, ModelSize, intra_threads)` 读取 PaddleX 模型目录内的 `inference.onnx` 和 `inference.yml`。
- `Capture::start(ctx, frame)` 从 eframe 当前窗口句柄开始。Windows capture 先隐藏主窗口并等待 `DwmFlush`，再用 GDI 捕获虚拟桌面。Win32 选择窗口按物理像素覆盖虚拟桌面，鼠标拖动绘制边框，松开后只将边框内裁剪图送入 OCR。
- Per-Monitor V2 DPI awareness 在 eframe 创建窗口之前设置。如果设置失败而现有线程 context 不是 PMv2，截图按钮必须禁用。

## 模型信息和运行

模型目录结构必须按模型大小配对。

```text
PP-OCRv6_small_det_onnx/inference.onnx
PP-OCRv6_small_det_onnx/inference.yml
PP-OCRv6_small_rec_onnx/inference.onnx
PP-OCRv6_small_rec_onnx/inference.yml
```

tiny 或 medium 使用同样结构并替换文件夹里的 size 名称。不要把权重提交到 Git。模型 README metadata 显示 Apache-2.0。发布模型时需要附模型相关许可和署名。还没有做正式模型 checksum/发布包。

在有官方 PaddleOCR 安装和已下载模型的开发机运行。

```bash
cd rust
TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" \
TIANRUO_OCR_MODEL=small \
cargo run --release -p tianruo-desktop
```

`TIANRUO_OCR_MODEL` 支持 `tiny`、`small`、`medium`，默认 `small`。`TIANRUO_PADDLE_MODELS` 未设置时程序寻找 exe 旁的 `models/`。

外部 PaddleOCR evaluator 环境安装。

```bash
python -m pip install -r rust/tools/requirements-paddle-benchmark.txt
```

## 性能证据与边界

当前基准记录在 `benchmarks/ppocrv6-linux-smoke.md`。测试使用 Intel Core i5-13600KF host，但容器只暴露 4 个逻辑 CPU。完整输入图为仓库 `images/6752d5502fadfb2c5d7bfc4a15004997713f7aafed5b2b1e8766ec6723a0d4e3.png`，尺寸 1718×926。

PP-OCRv6 ONNX pipeline 的 full image 结果大约为 tiny p50 268 ms、small p50 681 ms、medium p50 2566 ms。Rust backend 设 2 个 intra-op threads，完整图 7 次 warm runs 大约 tiny p50 203 ms、small p50 706 ms。小 crop 480×90 上 tiny、small、medium 都逐字识别出两行目标文本，Rust tiny p50 约 20 ms。

这些值只能用于模型候选和本机 smoke 测试。它们不是旧版对比。Python pipeline 和 Rust preprocessing/runtime 路径不同，因此不把两者差值归因成 Rust 框架带来的提升。厂商 PP-OCRv6 识别分数 tiny/small/medium 是 73.5/81.3/83.2，属于 Paddle 自己的测试集，也不等价于本应用的准确率。

官方 PaddlePaddle CPU pipeline 在这台环境的首次运行曾报 PIR/oneDNN `NotImplementedError`。ONNX Runtime 路径运行成功。Windows ONNX runtime 和真实 Windows 延迟仍需用户目标机验证。

## 验证命令

下面命令在 `rust/` 工作目录执行。

```bash
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --release --locked
cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked
```

模型集成测试默认 `ignored`，因此普通绿色测试不会证明 OCR 真能推理。需要模型时显式运行。

```bash
TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" \
TIANRUO_OCR_FIXTURE=/path/to/labeled-crop.png \
cargo test -p tianruo-paddle-ocr --test official --locked -- --ignored

TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" \
TIANRUO_OCR_FIXTURE=/path/to/test-image.png \
cargo test -p tianruo-desktop recognize_dropped_fixture --locked -- --ignored
```

当前已跑过 all sizes known-crop test 和 desktop OCR worker integration。该 known crop 只有两行文字，不能替代代表性评测集。

Rust backend 基准。

```bash
cargo run --release -p tianruo-paddle-ocr --features benchmark \
  --example benchmark -- "$HOME/.paddlex/official_models" \
  images/6752d5502fadfb2c5d7bfc4a15004997713f7aafed5b2b1e8766ec6723a0d4e3.png \
  tiny 1 7
```

## 未完成项，按价值优先

### P0，任何性能或质量结论前

1. 找到旧版 PP-OCRv3/v2 权重以及真实用户截屏标注集，固定相同输入比较 old/new CER、WER、漏框、行序、冷启动、p50/p95 和 RSS。没有这两项不能判定质量 non-regression。
2. 评估 PP-OCRv6 text-line orientation 模型。当前 Rust `PaddleOcr` 实现 detector + crop + CTC decoder，没有迁移旧版 AngleNet/text orientation classifier。旋转 90/180 度文本可能受影响。
3. 复测 Windows 10/11 区域框选改动。确认混合 DPI 多屏时边框与鼠标一致、只识别框内区域、取消/托盘隐藏正常；既有剪贴板、IME、Ctrl+Shift+F4、tray menu、close-to-tray 验收已由用户报告通过。

### P1，发布前

1. 固定官方模型 commit/revision 和 SHA-256，打包 tiny/small/medium 的选定配对，写发布目录与许可注释。
2. 明确应用设置持久化。当前 model size 主要由环境变量控制，未做完整设置 UI 或旧 `Data/my.Config` 导入。
3. 给 Windows 构建加 CI/release artifact。现在只有 Linux tests 和 MSVC target `cargo check`，没有 Windows runtime test。
4. 为公开结果定义标准化和中文 WER tokenization。当前 evaluator CER 是 Unicode scalar codepoints including whitespace，WER 是 Unicode whitespace split。

### P2，之后再决策

- GPU backend，先使用 CPU 模型基线/测试套件。
- 恢复历史记录、设置迁移和其他用户功能。此会话明确将 cloud OCR/translation、table/QR/barcode 放到首期范围外。若用户扩大范围再重评。

## 操作注意事项

- 不要删除/覆盖旧 C# 项目，它是行为基线和回退来源。
- 不要把 `target/`、模型权重、临时截图、Python `__pycache__` 加入提交。`rust/.gitignore` 已忽略 Rust target 和该工具缓存。
- `OcrWorker` generation 必须单调递增。UI 手工编辑结果后会清除 pending，防止旧 OCR 返回覆盖手工文字。
- `Capture` 要在 DPI setup 之后用当前 eframe `Frame` 的 HWND。不要改回固定 sleep 的 hide/capture 次序。
- `cargo test --workspace` 里的 ignored model tests 需要显式 `--ignored` 执行。
- `ort` 是 `2.0.0-rc.15`，ONNX Runtime 的社区 Rust binding，仍要关注依赖升级和 Windows runtime 打包。
- 本 handoff 记录代码事实和现有测试，不能将 `cargo check` 描述成实际 GUI 行为已验证。
