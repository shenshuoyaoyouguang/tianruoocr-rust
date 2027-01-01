# 下一位 AI 的项目交接说明

最后更新日期：2027-01-01

## 先读什么

1. 本文件。它记录当前重写的目标、证据、约束和未完成项。
2. `README.md`。它说明 Rust 工作区运行方法和模型路径。
3. `benchmarks/ppocrv6-linux-smoke.md`。它记录本机测试配置和实际测量结果。
4. `crates/core/src/lib.rs`、`crates/core/src/worker.rs`、`crates/paddle-ocr/src/lib.rs`、`apps/desktop/src/main.rs`。这些是跨模块边界和主业务路径。

不要假设上下文中还有此前对话记忆。当前唯一工作目标是在 Windows 10/11 上重写本地 OCR 桌面核心，CPU 首发，GPU 后续。本仓库就是独立 Rust 项目，旧 C# 项目保留在原仓库。

此前的 `.omx/` 计划文件属于本地工具状态，不作为本次提交的交接依赖。此文件和 `README.md` 是下一个 AI 的持久上下文入口。

## 当前状态

- Rust 重写已加入本地 OCR 编辑流程、拖入 PNG/JPEG、Windows 虚拟桌面截图框选、剪贴板、Ctrl+Shift+F4、托盘显示/隐藏/退出和关闭到托盘。
- 模型权重没有放进仓库。此前使用官方 PaddleOCR 下载到用户目录 `~/.paddlex/official_models` 的模型做测试。
- 此前版本已由用户在 Windows 实机验收，除截图区域选择交互外其余项目通过；该结论不自动覆盖本轮界面改造。选区现已改为桌面物理像素拖框并返回框内图像，仍需复测混合 DPI 多屏。
- 本轮已接入浅色主题、720/600/420 三档主窗口、查找/空状态、设置与旧版导入模态、历史抽屉、识别取消、指标与统一复制提示；次级层互斥，过期与取消结果不覆盖文本或写入历史。T09 抽取公共测试支撑并新增 8 条组合回归，布局反馈另补 4 条；默认工作区实际 288 通过、4 ignored，桌面 191 通过、2 ignored。
- Windows 实机启动检查已观察到浅色首帧、small/2 线程就绪、单主窗且无额外可见终端；使用独立测试配置并禁用测试热键，没有执行真实窗口里的 OCR 操作或六项桌面冒烟。该结论仅覆盖被测构建的启动，最终构建版本和截图以仓库外交付报告为准，其余交互仍按下文清单补验。
- 根据用户实际观感反馈，主操作栏保留截图、选择图片、复制全部，合并复制/合并断行/查找替换归入“文字工具”；历史与设置靠右，快捷键只在悬停提示中显示。720/600 宽度一排，420 宽度分两排；原动作名称、剪贴板内容、选择取消与识别语义保持。
- 页头背景和底边铺满可用宽度；空态说明、编辑入口与按钮整体紧凑居中。扩展原有几何测试覆盖三档窗口和宽窗口两种高度，没有增加测试条数；实机结果以仓库外交付报告为准。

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
Cargo.toml                    workspace
Cargo.lock                    所有 Rust 依赖锁定
README.md                     构建运行概览
HANDOFF.md                    本交接文档
apps/desktop/                 eframe 桌面 UI、文件拖放、截图选择、托盘和热键
crates/core/                  图像校验、OCR 类型、参数校验、latest-only worker
crates/evaluator/             CER、WER、p50/p95/max
crates/onnx/                  ort CPU ONNX session wrapper 和 probe 示例
crates/paddle-ocr/            PP-OCRv6 preprocessing、DB 检测后处理、crop、CTC decoder
crates/windows-platform/      GDI 虚拟桌面捕获、DPI helper、屏幕区域裁剪
models/README.md              外置模型目录约定和许可说明
benchmarks/                   基准结果和重现说明
tools/benchmark_paddleocr.py  PaddleOCR 3.8 官方 ONNX pipeline 基准工具
```

### 重要接口

- `tianruo_core::ImageInput` 要求非零宽高、足够 stride 和精确 `stride × height` bytes。图像边界应继续执行校验。
- `OcrOptions` 是 PP-OCRv6 detector 配置。参数由 `validate()` 检查。
- `OcrBackend` 接收 `OcrRequest`，结果必须回显 generation。
- `OcrResult::metrics` 包含总耗时、检测耗时、裁剪识别耗时、块数、字符数、行数及字符加权置信度。`OcrMetrics::from_blocks` 与 `text()` 共用块间换行拼接：字符数包含拼接换行，行数严格等于非空文本的 `text().lines().count()`，空文本为0；置信度只按各块原文本的字符数加权，不计额外分隔换行，无块或权重总和为0时为 `None`。真实后端用 `Instant` 计时并截断到整毫秒，满足 `total_ms + 1 >= detect_ms + recognize_ms`；测试桩可用默认零耗时。
- `OcrWorker` 只保留最新待处理任务，旧任务结果会被丢弃。`Drop` 是非阻塞的，显式 `shutdown` 才会 join。
- `OcrWorker::cancel(generation)` 仅取消匹配的排队/执行请求；`try_recv_event()` 返回带 generation 的 `OcrEvent`，过期进度与结果均丢弃。`Cancelled` 不覆盖已有文字、不写历史、不弹识别失败，旧 backend 的默认 `recognize_with` 仍委托 `recognize`。取消注册 guard 释放不等待已复制或正在执行的通知，不能把 `drop` 当作旧回调全部结束的屏障；每次 ONNX 推理使用独立终止选项，避免取消污染下一次请求。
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

tiny 或 medium 使用同样结构并替换文件夹里的 size 名称。不要把权重提交到 Git。模型 README metadata 显示 Apache-2.0。发布模型时需要附模型相关许可和署名。[模型清单](models/manifest.toml)已固定各模型的 revision 和 SHA-256，校验和打包步骤见[模型说明](models/README.md)。

在有官方 PaddleOCR 安装和已下载模型的开发机运行。

```bash
TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" \
TIANRUO_OCR_MODEL=small \
cargo run --release -p tianruo-desktop
```

Windows 桌面入口仅在非调试、非测试构建时启用 GUI 子系统：正常 `--release` 生成的 exe 直接打开时不额外弹出终端；不加 `--release` 的调试构建和测试程序保留终端输出。发行文件应核对 PE 子系统值为 `2`（Windows GUI），测试程序应为 `3`（Windows Console）；G4 提交 `67fcca85` 已实机观察到浅色首帧、small/2 线程就绪和无额外可见终端；该证据只覆盖当次程序，最终产物仍需快速复验。

`TIANRUO_OCR_MODEL` 支持 `tiny`、`small`、`medium`，默认 `small`。环境变量优先于已保存的模型设置。模型目录按 `TIANRUO_PADDLE_MODELS` 指定目录 → 非空已保存目录 → exe 旁的 `models/` 依次选择。旧版检测参数可预览并应用到当前会话。

外部 PaddleOCR evaluator 环境安装。

```bash
python -m pip install -r tools/requirements-paddle-benchmark.txt
```

## 性能证据与边界

当前基准记录在 `benchmarks/ppocrv6-linux-smoke.md`。测试使用 Intel Core i5-13600KF host，但容器只暴露 4 个逻辑 CPU。完整输入图为仓库 `images/6752d5502fadfb2c5d7bfc4a15004997713f7aafed5b2b1e8766ec6723a0d4e3.png`，尺寸 1718×926。

UI 重设计另有 [Windows 本机交错测量](benchmarks/ui-redesign-perf.md)：small、2线程、760×260固定样例，旧新各49个样本；p50 为62.6113→62.2221ms，p95为64.3184→64.6668ms，平均RSS增加2.921875MiB。首次异常变慢、重复测量与适用边界均保留，不能据此宣称明显提速或进程内存降低，也不能与不同输入的Linux大图结果直接比较。本机small官方与桌面真模型测试已实际运行；tiny/medium/方向模型没有验证。

PP-OCRv6 ONNX pipeline 的 full image 结果大约为 tiny p50 268 ms、small p50 681 ms、medium p50 2566 ms。Rust backend 设 2 个 intra-op threads，完整图 7 次 warm runs 大约 tiny p50 203 ms、small p50 706 ms。小 crop 480×90 上 tiny、small、medium 都逐字识别出两行目标文本，Rust tiny p50 约 20 ms。

这些值只能用于模型候选和本机 smoke 测试。它们不是旧版对比。Python pipeline 和 Rust preprocessing/runtime 路径不同，因此不把两者差值归因成 Rust 框架带来的提升。厂商 PP-OCRv6 识别分数 tiny/small/medium 是 73.5/81.3/83.2，属于 Paddle 自己的测试集，也不等价于本应用的准确率。

官方 PaddlePaddle CPU pipeline 在这台环境的首次运行曾报 PIR/oneDNN `NotImplementedError`。ONNX Runtime 路径运行成功。Windows目标机的完整桌面交互、多种输入尺寸和混合DPI仍需实机验证；上述单一small样例测量不能替代这些检查。

## 验证命令

下面命令在仓库根目录执行。

```bash
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --release --locked
cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked
```

测试分为纯逻辑、组件 kittest、真实 App kittest、ignored 真模型四层。共享支撑位于 `apps/desktop/src/test_support.rs`，原有 App 测试仍在 `main.rs`，新增跨面板回归在 `ui_tests.rs`。本轮 G4 → T09 → 布局反馈实跑默认工作区 276 → 284 → 288 通过、4 ignored 不变；桌面 179 → 187 → 191 通过、2 ignored 不变。单跑桌面用 `cargo test -p tianruo-desktop --locked`，单跑新增组合用 `cargo test -p tianruo-desktop --locked ui_tests::`；精确用例在末尾加 `-- --exact --nocapture` 并传入完整测试名。Toast 过期用可指定时刻的查询验证，不实际等待 1.8 秒；不启用快照或改动依赖。

模型集成测试默认 `ignored`，因此普通绿色测试不会证明 OCR 真能推理。需要模型时显式运行。

```bash
TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" TIANRUO_OCR_MODEL=small \
TIANRUO_OCR_FIXTURE="$PWD/apps/desktop/tests/fixtures/ocr_sample.png" \
cargo test -p tianruo-paddle-ocr --test official --locked -- --ignored

TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" TIANRUO_OCR_MODEL=small \
TIANRUO_OCR_FIXTURE="$PWD"/apps/desktop/tests/fixtures/ocr_sample.png \
cargo test -p tianruo-desktop recognize_dropped_fixture --locked -- --ignored
```

官方测试使用仓库中的合成文本 fixture。先在未设置 `TIANRUO_TEXTLINE_ORIENTATION_MODEL` 时运行，再将它设为 PP-LCNet_x1_0_textline_ori 的 `inference.onnx` 路径重跑官方测试，覆盖 180° 倒置文本行。

Rust backend 基准。

```bash
cargo run --release -p tianruo-paddle-ocr --features benchmark \
  --example benchmark -- "$HOME/.paddlex/official_models" \
  apps/desktop/tests/fixtures/ocr_sample.png \
  tiny 1 7
```

## 待补验证

本轮界面改造仍需 Windows 10/11 实机逐项验证：原生图片/模型目录/旧配置选择框的选择与取消及中文位置；模态所属窗口、焦点与 IME 组合输入；三档主窗和模态/抽屉的字体、缩放观感；托盘图标/菜单与状态切换、关闭到托盘后恢复、默认热键与完整 OCR 流程。以下新增项目均未在实机验证，G4 的启动观察不替代这些交互。

### 旧版与新版对比（#48）

1. 找到旧版 PP-OCRv3/v2 权重以及真实用户截屏标注集，固定相同输入比较 old/new CER、WER、漏框、行序、冷启动、p50/p95 和 RSS。没有这两项不能判定质量 non-regression。
2. 已加入可选 PP-LCNet 文本行方向模型支持。合入前需在官方模型和代表性截图上验证 180° 文本行纠正。旧版 AngleNet 兼容性仍需单独评估。
3. 复测 Windows 10/11 区域框选改动。确认混合 DPI 多屏时边框与鼠标一致、只识别框内区域、取消/托盘隐藏正常；既有剪贴板、IME、Ctrl+Shift+F4、tray menu、close-to-tray 验收已由用户报告通过。

### 依赖升级（#47）

T10 结论（2027-01-01）：**受限于 `api-32`，本轮不升级 1.32**。[crates.io 的 ort 版本接口](https://crates.io/api/v1/crates/ort)返回的最新版本仍是工作区锁定的 `2.0.0-rc.15`；发布包 `Cargo.toml` 的 `[features]` 最高为 `api-31`，没有 `api-32`。其 `load-dynamic` 启用 `std`、`preload-dylibs`、`ort-sys/disable-linking`，不包含 `download-binaries`。所有平台现已显式关闭默认功能，仅使用 `load-dynamic` + `api-31`，非 Windows 不再在构建期下载运行库。运行时须预先安装平台对应的 CPU ONNX Runtime 1.31+，通过 `ORT_DYLIB_PATH` 指向动态库，见 [README](README.md#current-prototype)。Windows 的 [CI 下载脚本](tools/ci/setup-onnxruntime.ps1)与[打包脚本](tools/package-runtime.ps1)继续固定 `1.31.0`，来源与 SHA-256 保持原值；`runtime.json` 继续由打包脚本的 `$version` 输出 `1.31.0`。

迁移复核命令：`cargo tree -p tianruo-onnx -e features --target x86_64-unknown-linux-gnu --locked --offline` 不得包含 `download-binaries`、`fetch-models`、`ureq`、`hmac-sha256`、`lzma-rust2`；依赖已缓存后，`cargo build -p tianruo-onnx --locked --offline` 无需运行库即可编译。Windows CI 已加入同一依赖树检查。T10 验证覆盖 Windows 全量测试、MSVC 检查、release 构建与已安装 small 真模型回归；原始输出随 T10 交付报告保存，不将模型或本机配置入库。Linux/macOS 原生编译与运行未在本机验证；依赖树检查不能代替这些平台的运行测试。

复查条件：crates.io 发布具有 `api-32` 的绑定版本时再评估 1.32 升级；只更新迁移必需的包，并同时核对两份脚本的版本、官方来源、归档及各文件 SHA-256、`runtime.json` 和加载错误提示。由于本轮没有更换运行库，未运行 1.31→1.32 的 small 1/2 线程各 ≥7 次性能比较；不能据此声明 1.32 无退化。升级时须补做这些比较，并记录实际加载版本及 p50/p95/RSS。

升级绑定或运行库前后，在同机、同模型和同输入下记录实际加载版本，比较 p50、p95 和 RSS。合入前需通过 Linux 工作区测试、Windows MSVC 目标检查和原生 release 构建、官方 tiny/small/medium 回归及启用方向模型的集成测试。更换 Windows DLL 时同步核对来源、版本和 SHA-256。

### Windows 混合 DPI 框选（#24）

2027-01-01，本轮已在 Windows 完成无头测试和编译检查；实机仅观察浅色首帧、small 就绪与无额外可见终端，没有验收以下框选和系统交互，下面均为待实机验证项。Windows 10 和 11 目标机分别记录构建版本、显示器分辨率、缩放、排列、实际结果和失败截图；框内外放置不同文字以定位裁剪边界。自动测试和源码资源审查不能替代本表。

| 显示配置/场景 | 操作 | 通过条件 | 本轮结果 |
|---|---|---|---|
| 单屏 100% | 用截图按钮正向、反向拖框 | 选区外55%压暗，2物理像素圆角蓝框、外白环、6×6白色手柄跟随边界；无主窗口残影，只识别原图框内文字 | 未在实机验证 |
| 单屏 150% | 拖出570×138物理像素的选区 | 标签显示380×92 px；文字清晰，提示不留残影，裁剪边界正确 | 未在实机验证 |
| 主屏100%，副屏150%，副屏在左或上 | 用默认Ctrl+Shift+F4在副屏边缘正向、反向框选 | 负坐标下无偏移或裁切，标签按按下锚点屏DPI换算 | 未在实机验证 |
| 双屏125%和200% | 双向跨屏拖框，交换主屏后重试 | 边界无跳动，两屏文字完整，分别按各自锚点DPI显示尺寸 | 未在实机验证 |
| 提示背景与避让 | 框中央窄长区域、贴边区域、全屏区域，再取消重来 | 提示具有82%深色透明层和8逻辑像素高斯模糊；有空位时避开选区，允许贴边；真无空位时仍顶部居中显示，拖动不被阻挡 | 未在实机验证 |
| 取消与窗口恢复 | 分别Esc、右键、任一边不足4物理像素后松开；另测框选中从托盘隐藏 | 普通取消恢复主窗口；托盘隐藏后保持隐藏；均无残留选框或新OCR，显示后可再次截图 | 未在实机验证 |
| 托盘100%/150%/200% | 查看图标与菜单，显示/隐藏，菜单截图和双击截图，最后退出 | 图标清楚，标题禁用，显隐项互斥，截图项始终可点击，双击框选与退出正常 | 未在实机验证 |
| 热键不可用 | 用已有热键禁用设置启动并打开托盘菜单 | 菜单显示“截图识别（快捷键不可用）”且可点击 | 未在实机验证 |
| 托盘状态 | 经历就绪、识别中、模型未加载并悬停图标 | 菜单标题和tooltip带当前状态词，无旧状态残留 | 未在实机验证 |
| Explorer重建 | 在授权的测试桌面重启Explorer，再观察托盘 | 图标、tooltip与菜单恢复；恢复由tray-icon内置处理 | 未在实机验证；本轮未执行系统操作 |
| GDI资源 | 多次进入/取消、连续拖动，观察任务管理器GDI对象数 | 同次框选内稳定；退出浮层后资源回到基线附近 | 未在实机验证；源码创建/释放关系已审查 |
| 原生选择框 | 分别打开图片、模型目录、旧配置选择框，选择及取消并使用中文位置 | 归属主窗口，取消不修改文本或配置，选择后对应动作正确 | 未在实机验证 |
| IME 与模态焦点 | 在编辑器及设置/导入中用中文输入法组合输入，Tab/Shift-Tab/Esc | 组合文字完整，焦点不落背景，关闭与取消规则正确 | 未在实机验证 |
| 三档窗口与次级层 | 720/600/420 宽度打开设置、导入、历史并调整字体/缩放 | 无裁切，页脚可操作，抽屉与编辑器观感正确 | 未在实机验证 |
| 关闭到托盘与恢复 | 点击主窗口关闭，再从托盘显示并继续识别 | 不意外退出，文本保留，恢复后仍可识别 | 未在实机验证 |
| 原有桌面冒烟 | 使用原参数运行tools/smoke/desktop-smoke.ps1并保留结果 | 原有热键、Esc、框选OCR、关闭到托盘断言通过 | 未运行，既有断言未修改 |

托盘五种16/20/24/32/48像素PNG是本次程序绘制的原创扫描框图标，内嵌于程序，按当前缩放选择最近尺寸。菜单包含“天若 OCR · 当前状态”禁用标题、截图项、显隐互斥项和退出；`capture_label()`保留原半角括号快捷键格式。`Shell::set_status`负责刷新标题和tooltip，桌面生命周期已通过统一反馈模型调用该入口；自动测试与接线存在不等于真实托盘状态切换已验收。

提示背景的缓存只读取一次框选持有的原始截图，最多保留8个局部模糊区域，DPI对应的模糊半径变化时失效；当前选区遮罩每帧重新合成。画笔、画刷、字体按浮层生命周期创建并释放，不在鼠标移动时新建GDI对象。OCR始终裁剪原始截图，提示和压暗不写回输入图像。以上为实现与自动证据边界，实时拖动观感及实际句柄数仍按表验证。

[CI workflow](.github/workflows/ci.yml) 已配置格式检查、Clippy、workspace tests、release build 和 small-model OCR smoke；[desktop smoke workflow](.github/workflows/desktop-smoke.yml) 覆盖交互式 Windows 桌面。发布前仍需在目标机验证 DLL 加载、模型推理和上述交互。

公开对比结果时需说明文本标准化和中文分词规则。GPU 后端留到 CPU 基线建立后再评估。

## 操作注意事项

- 不要删除/覆盖旧 C# 项目，它是行为基线和回退来源。
- 不要把 `target/`、模型权重、临时截图、Python `__pycache__` 加入提交。`.gitignore` 已忽略 Rust target 和该工具缓存。
- `OcrWorker` generation 必须单调递增。UI 手工编辑结果后会清除 pending，防止旧 OCR 返回覆盖手工文字。
- `Capture` 要在 DPI setup 之后用当前 eframe `Frame` 的 HWND。不要改回固定 sleep 的 hide/capture 次序。
- `cargo test --workspace` 里的 ignored model tests 需要显式 `--ignored` 执行。
- 本 handoff 记录代码事实和现有测试，不能将 `cargo check` 描述成实际 GUI 行为已验证。
