# 并行开发契约 · UI 重设计（v1）

> **优先级**：本文件与 `docs/ui-design/UI_DESIGN.md` §7.1 的模块命名是唯一权威；`docs/ui-design/UI_REDESIGN_TASKS.md` 中早期使用的临时命名（`views/main_window.rs`、`views/feedback.rs`、`views/history.rs`、`views/dialogs.rs`）作废，按本文件映射为 `panels/*` 与 `state.rs` / `history.rs`。
> **变更流程**：任何子代理不得自行修改本文件。需要新增/修改公共签名时，在最终报告写 `CONTRACT_CHANGE_REQUEST`（含理由、最小 diff 建议、受影响任务）。主代理批准后在「变更记录」追加，并通知相关子代理。未批准前按现有契约实现。

## 1. 文件所有权（谁写谁）

| 路径 | 所有者 | 其他人权限 | 说明 |
|---|---|---|---|
| `apps/desktop/src/theme.rs` | T01 | 只读 | 令牌常量、`apply(ctx)`、对比度单测 |
| `apps/desktop/src/widgets/**` | T02 | 只读 | 只暴露语义 API；消费方在 T02 合入后以源码为准 |
| `apps/desktop/src/state.rs` | T04A | 只读 | 纯状态机/视图模型，**禁止依赖 egui/widgets** |
| `apps/desktop/src/history.rs` | T06B | 只读 | `HistoryEntry`、相对时间格式化、历史动作枚举 |
| `apps/desktop/src/panels/mod.rs`、`header.rs`、`action_bar.rs`、`editor_card.rs` | T03B | 只读 | 主窗口四段结构、断点、空状态、查找栏 |
| `apps/desktop/src/panels/feedback.rs` | T04B | 只读 | 状态胶囊/进度条/Alert/Toast 呈现与接线 |
| `apps/desktop/src/panels/history_drawer.rs` | T06B | 只读 | 288px 抽屉 |
| `apps/desktop/src/panels/settings_modal.rs`、`legacy_modal.rs` | T07B | 只读 | 480px 模态、表单与对比卡 |
| `apps/desktop/src/editor.rs` | T03B | 只读 | 仅查找栏/空状态/结果标题；查找选区算法不改语义 |
| `apps/desktop/src/settings.rs` | T07A（解析/校验/模型） / T07B（仅删除或替换 `Settings::ui` 函数体） | 只读 | 合并顺序 T07A → T07B |
| `apps/desktop/src/legacy_config.rs` | T07A | 只读 | 编码兼容、错误文案、对比数据 |
| `apps/desktop/src/shell.rs`、`apps/desktop/assets/tray/**`、`apps/desktop/tray.png` | T08 | 只读 | 托盘图标/菜单模型；旧 `tray.png` 由 T08 决定替换或删除 |
| `crates/windows-platform/src/dialog.rs`、`clock.rs`、`Cargo.toml`、`lib.rs`（追加导出） | T03A | 只读 | 原生文件/目录对话框、`reveal_in_explorer`、`local_now()` |
| `crates/windows-platform/src/selection.rs`、`window.rs`、`geometry.rs`（新增纯函数） | T08 | 只读 | 浮层绘制与 DPI 换算；`lib.rs` 只追加自己的导出 |
| `crates/core/src/lib.rs`、`worker.rs`（取消/进度/`OcrError::Cancelled`） | T05 | 只读 | 与 `crates/onnx/src/lib.rs`、`crates/paddle-ocr/src/**` 同属 T05 |
| `crates/core/src/lib.rs`（`OcrMetrics`、`OcrResult.metrics`）与 `crates/paddle-ocr/src/lib.rs`（计时/加权置信度） | T06A | 只读 | **在 T05 合入后的基线上工作**；不得改动取消/进度逻辑 |
| `crates/onnx/Cargo.toml`、`Cargo.lock`、`tools/*.ps1`、`.github/workflows/*`、`README.md`、`HANDOFF.md` | T10 | 只读 | `crates/onnx/src/lib.rs` 仅允许改版本提示文案（约 28 行附近），不得动 `infer` |
| `apps/desktop/src/test_support.rs`（新增）、`main.rs` 测试段抽取 | T09 | — | W5 收口 |
| `apps/desktop/src/main.rs` | 共享胶水文件 | 按下表区域 | 只做最小接线，冲突由主代理裁决 |

**`main.rs` 区域约定（行号为 W0 基线）**

| 任务 | 允许区域 |
|---|---|
| T01 | `main()` 21–42 行；`Desktop::start` 133–151（调用 `theme::apply`） |
| T02 / T03A / T04A / T06A / T07A / T07B / T08 / T10 | 默认不改 `main.rs`；T06A 仅改测试模块内的 `OcrResult` 构造点；T07B 仅改 `windows()` 355–437 与相关字段/状态文本；其余见各自任务 |
| T05 | `begin_request`/`submit_image`/`cancel_ocr` 相关 240–313 行与 `logic()` 464–477 的结果轮询段；不得动 `ui()` |
| T03B | `ui()` 480–557 行与必要的 `Desktop` 视图字段（如 `hovered_files`）；**保留 `self.windows(ui.ctx())` 调用**，不删浮动窗（由 T07B/T06B 替换） |
| T04B | `Engine`/`EngineState`/`check_model_files`/`load_engine`/`poll_engine`/`engine_failed`/`receive`（44–360）、字段区 98–131、`logic()` 441–478、反馈槽位接线（T03B 合入后基于最新代码） |
| T06B | `history` 字段、`record_history`、`trim_history`、`receive` 中写历史一行、新布局中的抽屉调用点 |
| T09 | `#[cfg(test)] mod tests`（560–1455）与新建 `test_support.rs` |

**G0 基线占位（主代理在 W0 提交，子代理不得改 `mod` 声明）**

- `main.rs` 顶部新增：`mod history; mod panels; mod state; mod widgets; mod theme;`（以及 T09 之后的 `mod test_support;`）。
- 预建空文件（或只有 `//! placeholder owned by <TASK>` 注释）：`theme.rs`、`state.rs`、`history.rs`、`widgets/mod.rs`、`panels/mod.rs`。
- `panels/mod.rs` 预置：`pub mod action_bar; pub mod editor_card; pub mod feedback; pub mod header; pub mod history_drawer; pub mod legacy_modal; pub mod settings_modal;`，并预建对应的**空文件**（空模块在 Rust 中合法，T03B 合入时自行向 `header.rs` 等填内容；`feedback.rs` 等由各自所有者填充）。
- W0 提交后 `cargo check -p tianruo-desktop --locked` 必须通过。占位文件在被所有者填充前不得写任何 `todo!()`（避免运行时 panic）。

## 2. 冻结的公共接口

> 下游任务在依赖合入后直接读源码适配；下列签名是**最低承诺**，实现可增加额外项，但不得改名/改参数顺序/改返回语义。

### 2.1 `theme.rs`（T01，P0）

- 常量名沿用 `UI_DESIGN.md` §7.2 参考实现：`PRIMARY_50/100/200/300/500/600/700/800`、`SURFACE`、`N25`、`CANVAS`、`N100`、`BORDER`、`BORDER_STRONG`、`TEXT_DISABLED`、`TEXT_TERTIARY`、`TEXT_SECONDARY`、`TEXT_PRIMARY`、`SUCCESS_FG/BG/BD/SOLID`、`WARN_FG/BG/BD/SOLID`、`DANGER_FG/BG/BD/SOLID`、`R_XS=4`、`R_SM=6`、`R_MD=8`、`R_LG=12`、`SHADOW_CARD/TOAST/DIALOG`、`WINDOW_DEFAULT=[720.0,520.0]`、`WINDOW_MIN=[420.0,360.0]`、`MODAL_WIDTH=480.0`、`DRAWER_WIDTH=288.0`、`HEADER_H=48.0`、`EDITOR_LINE_H=26.0`、`style_editor()`、`style_dialog_title()`。
- 必补令牌（按 UI_DESIGN §3 取值，命名自定并在 rustdoc 列出）：`OVERLAY_DIM`（rgba(15,23,42,.55)）、`MATCH_BG`=#FDE68A、`MATCH_CURRENT_BG`=#FCD34D、焦点环 `FOCUS_RING`=#93C5FD、`FOCUS_RING_WIDTH=2.0`、间距常量（4/8/12/16/24/32）与按钮高度（`BTN_LG=36.0`、`BTN_MD=32.0`、`BTN_SM=28.0`）。
- `pub fn apply(ctx: &egui::Context)`：锁定浅色（`ctx.set_theme(egui::Theme::Light)` + `Visuals::light()`），写入 Visuals/Spacing/TextStyles，**幂等**，可在 `main()` 闭包（`cc.egui_ctx`）或首帧调用。
- 不内嵌字体文件；依赖 `default_fonts` + `system_fonts`。色值字面量只允许出现在 `theme.rs`（`smoke`/测试除外）。

### 2.2 `widgets/**`（T02，P0）

`widgets/mod.rs` 至少重导出以下名称，具体参数以 T02 合入后的 rustdoc 为准：

- `button` 模块：`ButtonKind { Primary, Secondary, Ghost, Danger }`、`ButtonSize { Lg, Md, Sm }`、`pub fn button(ui, label: &str, kind, size) -> Response`、`primary_button(ui, label) -> Response`、`secondary_button`、`ghost_button`、`toggle_button(ui, label, selected: &mut bool) -> Response`、`icon_button(ui, glyph: &str, tooltip: &str) -> Response`（AccessKit 名称 == tooltip，热区 ≥ 32×32）。
- `pill` 模块：`PillState { Ready, Busy, Loading, Error, Neutral }`、`status_pill(ui, state: PillState, label: &str, detail: Option<&str>, compact: bool) -> Response`（Busy 时可带耗时；圆点/进度 spinner；紧凑态仅圆点+状态词，detail 进 Tooltip）。
- `banner` 模块：`BannerKind { Success, Warning, Danger, Info }`、`AlertBanner<'a> { kind, title: Option<&'a str>, body: &'a str, mono_paths: &'a [String], actions: &'a [BannerAction<'a>], dismissible: bool }`、`BannerAction<'a> { label: &'a str, primary: bool }`、`BannerOutcome { None, Action(usize), Dismissed }`、`alert_banner(ui, AlertBanner) -> BannerOutcome`。长路径走等宽横向/纵向滚动区，不得撑宽父布局。
- `toast` 模块：`ToastKind { Info, Success, Error }`、`ToastState`（`Default`）：`show(&mut self, text: impl Into<String>)`、`show_kind(&mut self, kind: ToastKind, text: impl Into<String>)`、`visible_at(&self, now: Instant) -> Option<&str>`、`paint(&mut self, ctx: &egui::Context)`；持续 1800ms，新 toast 覆盖旧 toast 并重置计时，最多 1 条，底部居中。
- `kbd` 模块：`kbd(ui, keys: &str)`（键帽）；`tooltip` 统一 400ms 延迟（egui 提供延迟即可，不强制自绘）。
- `form` 模块：表单行（108px 定宽标签 + 控件，窄断点(available_width < 560) 上下布局；支持「需重启」徽标与帮助文案）、开关、分段选择、整数输入/Slider。供 T07B 使用。
- 约束：只读 `crate::theme::*`；不读取 `Desktop`；所有颜色/圆角/字号来自令牌。

### 2.3 `windows-platform`（T03A + T08）

```rust
// dialog.rs（T03A）
pub const FILE_DIALOG_SUPPORTED: bool = cfg!(windows);
pub fn pick_image_file(owner: Option<isize>) -> Result<Option<std::path::PathBuf>, tianruo_core::OcrError>;
pub fn pick_directory(owner: Option<isize>) -> Result<Option<std::path::PathBuf>, tianruo_core::OcrError>;
pub fn pick_legacy_config_file(owner: Option<isize>) -> Result<Option<std::path::PathBuf>, tianruo_core::OcrError>; // 过滤器 *.Config;*.xml;*.config，标题「选择旧版 my.Config」
pub fn reveal_in_explorer(path: &std::path::Path) -> Result<(), tianruo_core::OcrError>;

// clock.rs（T03A）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalDateTime { pub year: i32, pub month: u8, pub day: u8, pub hour: u8, pub minute: u8 }
pub fn local_now() -> LocalDateTime;

// geometry / selection 纯函数（T08，任意平台可测）
pub fn logical_size(px_w: u32, px_h: u32, dpi: u32) -> (u32, u32); // round(px*96/dpi)，下限 1
```

- 非 Windows：`pick_*`/`reveal_in_explorer` 返回 `Err(OcrError::Backend("仅 Windows 支持…".into()))`；`local_now()` 返回 UTC。
- 对话框调用方：T03B（`pick_image_file`）、T07B（`pick_directory`、`pick_legacy_config_file`）、T04B（`reveal_in_explorer`），不得在 `apps/desktop` 另写 Win32 对话框代码。
- `shell.rs`（T08）：`pub fn capture_label(&self) -> String` 语义保留（`截图识别 (Ctrl+Shift+F4)` / `截图识别`）；新增 `pub fn set_status(&mut self, status: &str)`（非 Windows 为空实现）；菜单模型 `menu_model(status, hotkey_label: Option<&str>, visible: bool)` 为纯函数可单测。

### 2.4 `state.rs`（T04A，纯逻辑，不依赖 egui）

```rust
pub enum EngineFailure { ModelMissing { root: PathBuf, missing: Vec<PathBuf> }, Runtime { detail: String }, LoadFailed { detail: String }, WorkerStopped { detail: String } }
pub enum EnginePhase { Loading, Reloading, Ready, Failed(EngineFailure) }
pub enum OutcomeKind { Success, Empty, Failure, Cancelled }
pub enum Layer { None, Settings, Import }               // 互斥；打开其一关闭另一；Esc/取消 → None
pub enum PillStatus { Ready, Busy, Loading, Error, Neutral }
pub enum AlertSeverity { Success, Warning, Danger, Info }
pub enum AlertAction { RetryLoad, RevealModelDir, RetryRequest, Dismiss }
pub struct AlertModel { pub severity: AlertSeverity, pub title: Option<String>, pub body: String, pub mono_paths: Vec<String>, pub actions: Vec<AlertAction>, pub dismissible: bool }
pub struct PillModel { pub status: PillStatus, pub label: String, pub detail: Option<String> }
pub struct FeedbackModel { pub pill: PillModel, pub alerts: Vec<AlertModel>, pub busy: bool, pub can_cancel: bool, pub progress_percent: Option<f32> }
```

- 必须提供纯函数把「引擎阶段 + 识别中/读图中 + 最近错误/空结果 + 警告列表」映射为 `FeedbackModel`（函数名自定，rustdoc 写明），以及 `EnginePhase`/`Layer` 的合法转换函数与 `OutcomeKind::from_completion` 类判定。**所有状态转换都有单测**；文案常量集中定义（便于 T04B 渲染与测试断言）。
- `EnginePhase::worker_stopped(detail: impl Display) -> bool` 为当前就绪工作线程停止的专用事件：只接受 `Ready` 并转为 `Failed(WorkerStopped { detail })`，其它阶段返回 false 且不修改。通用加载转换矩阵继续拒绝 `Ready → Failed`，调用方不得用虚构 `Reloading` 中转或忽略返回值。停止 Alert 标题为「识别线程已停止」，保留详情和已有文本说明，提供重试加载，胶囊为 Error /「识别不可用」，不伪装成模型缺失或初始化失败。

### 2.5 取消与进度契约（T05）

```rust
// crates/core/src/lib.rs
pub enum OcrEvent { Stage(OcrStage), Detecting, Recognizing { index: usize, total: usize } }
pub struct OcrControl<'a> { /* is_cancelled() -> bool; report(OcrEvent) */ }
impl OcrError { /* 新增 Cancelled 变体或等价构造，Debug/Display 可读 */ }
pub trait OcrBackend {
    fn recognize(&mut self, request: &OcrRequest) -> Result<OcrResult, OcrError>;
    // 默认实现委托 recognize，保证旧 stub 不需改动即可编译：
    fn recognize_with(&mut self, request: &OcrRequest, control: &OcrControl<'_>) -> Result<OcrResult, OcrError> { let _ = control; self.recognize(request) }
}
impl OcrWorker {
    pub fn cancel(&self, generation: Generation) -> bool;      // 正在执行或排队中的该 generation 标记取消；返回是否命中
    // 事件读取：保留/兼容 try_recv；新增进度读取（名称自定，如 try_recv_event -> Option<OcrUpdate>）
}
```

- 被取消请求不产生成功结果、不覆盖文本、不写历史、不弹错误；迟到结果仍按 generation 丢弃。
- `Desktop::cancel_ocr(&mut self)`（T05 在 `main.rs` 实现）：对 `pending` 调 `worker.cancel(gen)`、清 `pending`；T04B 接按钮。

运行库初始化补充（T05 原任务的最小追加）：`tianruo_onnx::initialize_runtime() -> Result<(), OcrError>` 仅调用现有、成功结果缓存的运行库初始化；`tianruo_paddle_ocr::initialize_runtime() -> Result<(), OcrError>` 转发该入口。两者不加载模型、不创建识别工作线程、不改变推理或取消语义。T04B 在模型文件校验后、模型加载前显式调用后者，并且只把该调用的错误转为 `EngineFailure::Runtime`；其余模型构建错误转为 `LoadFailed`，禁止按错误文字猜类别。只缓存成功、失败后可以重试的原规则保留；新增入口须有中文 rustdoc 和独立子进程验证。

### 2.6 `OcrMetrics`（T06A）

```rust
// crates/core/src/lib.rs
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OcrMetrics {
    pub total_ms: u64, pub detect_ms: u64, pub recognize_ms: u64,
    pub blocks: usize, pub chars: usize, pub lines: usize,
    pub confidence: Option<f32>, // 按字符数加权；无块为 None
}
pub struct OcrResult { pub generation: Generation, pub blocks: Vec<TextBlock>, pub metrics: OcrMetrics }
```

- 语义：`chars = text().chars().count()`；`lines = if text.is_empty() { 0 } else { text.lines().count() }`；耗时毫秒，`total_ms` 覆盖 detect+rec 全段；允许 `total_ms + 1 >= detect_ms + recognize_ms`。
- `paddle-ocr` 的 `recognize` 负责填真实值；测试 stub 可显式构造 `OcrMetrics::default()` 或自定义值。

### 2.7 历史与面板（T06B / T04B / T07B）

```rust
// history.rs（T06B）
#[derive(Clone)]
pub struct HistoryEntry { pub text: Arc<str>, pub metrics: OcrMetrics, pub at: std::time::Instant, pub local: crate::...LocalDateTime }
pub enum HistoryAction { Load(usize), Copy(usize), Clear, AdjustLimit }
pub fn format_relative(now: Instant, now_local: LocalDateTime, entry: &HistoryEntry) -> String; // 刚刚 / HH:MM / 昨天 HH:MM / MM-DD

// panels/history_drawer.rs（T06B）
pub fn show(ui: &mut egui::Ui, entries: &[HistoryEntry], now: Instant, now_local: LocalDateTime) -> Option<HistoryAction>;
```

- `Desktop::record_history(&mut self, text: Arc<str>, metrics: OcrMetrics)` 为最终唯一写历史入口：T04B 先以 `fn record_history(&mut self, text: &str)` 收敛旧逻辑并注释 `INTEGRATION(T06B)`；T06B 合并后改为接收 `Arc<str>` + metrics，在函数内部读取时间并更新调用点。`trim_history` 读取 `settings.history_limit`。
- `panels/feedback.rs`（T04B）：`pub fn area(ui: &mut egui::Ui, model: &FeedbackModel, toast: &ToastState, detail_open: &mut bool) -> Option<FeedbackAction>`，其中 `FeedbackAction { RetryLoad, RevealModelDir, RetryRequest, CancelRecognition, Dismiss(usize) }` 由 T04B 定义；绘制进度条 + Alert 列表（含路径等宽滚动与错误详情折叠）+ 取消按钮。状态胶囊只由 `header` 消费同一 `FeedbackModel.pill` 绘制一次，`area` 不重复绘制；Toast 仍由次级层入口末尾唯一绘制。
- `panels/settings_modal.rs` / `legacy_modal.rs`（T07B）：签名为 `pub fn show(ctx: &egui::Context, ... ) -> Option<SettingsModalAction>`（owner 可细化），通过 `egui::Modal` 全屏上下文层渲染，不依赖主窗口布局。
- 主窗口（T03B）在 `ui()` 中保留 `self.windows(ui.ctx())` 作为次级层入口；W3 时旧浮动窗仍可显示，W4 由 T04B/T06B/T07B 逐步替换成抽屉/模态。

### 2.8 `main.rs` 共享辅助（跨任务最终必须一致的语义）

- 所有复制入口（工具栏复制全部/合并复制、历史条目复制、自动复制）最终统一调用 `Desktop::copy_with_toast(&mut self, ctx: &egui::Context, text: &str)`：发 `ctx.copy_text` 且 `toast.show_kind(Success, format!("已复制 {} 个字符", text.chars().count()))`。T03B/T06B 先用 `ctx.copy_text`，主代理在 G4 合并后统一替换（grep `copy_text` 收口）。
- 对话框调用方：T03B（选择图片…）、T07B（浏览目录/文件、导入路径）、T04B（检查模型目录）只调用 §2.3 三个函数，不直接写 Win32。
- 「截图识别」主 CTA 的可查询文案固定为 `截图识别`（快捷键以独立 `kbd` 兄弟元素渲染，不拼进按钮名）；`capture_label()` 供托盘菜单使用保留 `截图识别 (Ctrl+Shift+F4)` 格式。

## 3. 文案与无障碍兼容（摘录 UI_DESIGN §7.4，作为改动底线）

| 现有测试文案 | 新界面要求 |
|---|---|
| `截图识别` | 主 CTA 可查询名保持 `截图识别`（`截图识别（仅 Windows）` 同理） |
| `复制全部`、`合并复制`、`合并断行`、`查找替换`、`历史`、`设置`、`重试加载模型`、`清空历史`、`复制`、`查找下一处`、`替换`、`全部替换`、`保存设置`、`读取并预览`、`应用到当前会话`、`恢复默认` | 保留同名按钮/菜单项；若确需改名，**同一任务内**同步更新 `main.rs` 测试段并列出映射 |
| `导入旧版参数` | 从主工具栏移入设置「高级」区；入口文案可保留 `导入旧版参数…`，原工具栏用例由 T03B 同步改写 |
| `未找到匹配项` | 查找无结果改为「未找到」时同步更新 `editor.rs` / `main.rs` 用例（T03B 负责） |
| `PP-OCRv6 · 正在加载模型…` / `PP-OCRv6 · 模型未加载` / `PP-OCRv6 Small · 拖入…` | 状态胶囊需通过 `widget_info` 或可见文本保持可断言；可改用例为新文案，但必须在 PR 报告中列明 |
| `初始化失败：模型文件缺失`、`识别失败`、`未识别到文字`、`无法读取图片…`、`当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用`、`检测边长：旧版 0，已调整为上限 4000` | AlertBanner/对比卡正文保留完整原字符串；测试用 `get_by_label_contains` 仍可命中 |

- 纯图标按钮必须有非空 AccessKit 名（与 Tooltip 一致）；`egui_kittest` 缺字形限制继续用 `.allow_missing_glyphs()`。

## 4. 变更记录

| 日期 | 变更 | 提出者 | 批准/通知 |
|---|---|---|---|
| 2027-01-01 | 初版冻结（G0） | 主代理 | 全部子任务 |
| 2027-01-01 | G0 预检消除 §2.7 的 String/Arc 表述冲突：最终 record_history 接收 Arc<str> 与 OcrMetrics，时间由入口内部读取，与 G4 一致 | 主代理 | T04B、T06B、T09 |
| 2027-01-01 | T05/T08 的 HANDOFF 与性能文档要求由主代理按子代理报告统一补入，子代理不越过 §4 文件所有权；既有 benchmark 参数中的 2 是预热次数，线程数原实现固定为 2，T05 须保留该参数兼容 | 主代理 | T05、T08、T10、T09 |
| 2027-01-01 | T01 对比度裁决：TEXT_TERTIARY 由参考值 #64748B 微调为 #627289，使其在 CANVAS 上达到 4.5638:1、SURFACE 上达到 4.8980:1，保留两种背景均 ≥4.5 的测试，不降低断言；DANGER_FG 按 §7.2 冻结值 #B91B1C。此处覆盖参考稿对应字面值 | T01 申请、主代理复算批准 | T01、全部后续 UI 任务、最终验收 |
| 2027-01-01 | T05 可追加 OcrCancellation、OcrControl 构造/检查/RAII 终止回调注册与 try_recv_event()->Option<(Generation,OcrEvent)>；保留原最低签名和默认实现，取消注册不得死锁或误终止后续请求 | T05、主代理 | T04B、T06A、T09 |
| 2027-01-01 | T02/T07B 表单断点澄清：UI_DESIGN §6 明确按主窗口逻辑宽度判断 <560 的窄屏；固定480宽的设置模态在宽窗口中仍用108标签列。组件须支持调用方传入 compact/窗口宽度的等价入口；独立组件可继续默认以自身可用宽度判断。此条覆盖任务中把模态内容宽度直接当窗口断点的简写 | 主代理预检 | T02、T07B、T09 |
| 2027-01-01 | T08 审查收口：提示条必须保留 rgba(15,23,42,.82) 与8px背景模糊，不批准实心底替代；优先顶部居中，碰撞后查找顶部左右及底部可用位置。真正全屏等所有位置均无空位时，保留顶部居中提示作为最后回退，允许此时与选区重叠，但不得阻挡拖动或污染原始裁剪像素。窄长中央选区不属于无空间 | 主代理、T08审查 | T08、T09、最终实机验收 |
| 2027-01-01 | T06A 的 HANDOFF 指标说明同样由主代理按报告统一收口；任务 §7 文档要求不扩大 §4 文件写入权限。子代理只写指标相关 rustdoc、允许代码与七项报告 | 主代理、W2预检 | T06A、T09 |
| 2027-01-01 | T06A 可追加 OcrMetrics::from_blocks(&[TextBlock])->Self 作为跨 crate 的唯一指标计算入口，耗时初始为0、由真实识别路径填充，chars/lines 必须与 OcrResult::text() 完全一致。原真模型用例比较整份结果时，保留 generation/blocks 与非计时指标等值断言，对每次真实耗时分别检查不变量；不得要求两次运行耗时相同，也不得减少原有文本、坐标、置信度与取消覆盖 | T06A申请、主代理批准 | T06A、T04B、T06B、T09 |
| 2027-01-01 | T07A 可将 Settings 的 model/directory 字段与 save(&Path) 开放为 pub(crate)，追加 save_default()->io::Result<()>，供 T07B 表单和显式临时位置保存测试调用；不改变字段类型、默认值、优先级或保存校验。save_default 委托原用户配置位置和同一原子保存入口，测试不得写真实用户配置 | T07A申请、主代理批准 | T07A、T07B、T09 |
| 2027-01-01 | W3 解决 T07B 独立编译与 Layer 单一真值的边界冲突：允许 T07B 在旧 ui() 中仅把设置/导入两个 toggle_value 调用改成按钮点击后调用 open_settings/open_import，保持原文案与位置，不重排布局、不改其它操作。G3 合并时主代理保留 T03B 新布局并将对应动作接到这两个方法；不保留 show_settings/show_legacy_import 可写兼容布尔 | 主代理预检裁决 | T03B、T07B、T09 |
| 2027-01-01 | W3 几何与交互矛盾收口：操作栏优先满足明确总高56与主按钮高36，垂直居中（上下10），覆盖“上下12”的算术冲突及HTML自增高度；品牌字取正式尺寸表13。查找栏按编辑卡片实际可用宽度换行，保证720窗口同时开288抽屉时仍可操作；主窗口断点规则不变。设置脏草稿的取消/Esc/X按T07B明确要求直接丢弃并关闭，不增加设计稿中的二次确认，恢复默认仍只改草稿 | 主代理、并行设计审计 | T03B、T07B、T06B、T09、最终验收 |
| 2027-01-01 | T04B 替换旧 EngineState 时，可在 windows() 的旧版参数 Apply 分支内最小适配新引擎存储访问与Ready守卫；保留T07B的校验、会话应用、反馈和Layer关闭语义，不改模态文件/布局。此项属于消除旧状态类型的必需接线，不扩大其它windows职责。热重载不得用非阻塞Drop等同等待旧推理退出，后台shutdown完成前不放行新worker推理 | 主代理、接口与OCR语义审计 | T04B、T07B、T09 |
| 2027-01-01 | W3/W4 单一绘制位置：header只接PillModel并绘制唯一状态胶囊，feedback::area保留冻结签名但只绘制进度/Alert/取消，覆盖原“area含胶囊”的重复职责；两者来自同一FeedbackModel。窄屏复制全部按UI_DESIGN §6常驻第二行，其余合并/查找操作收更多，覆盖T03B任务中“四项全部收入更多”的简写；查找栏明确总高44优先 | 主代理、接口/设计审计 | T03B、T04B、T06B、T09 |
| 2027-01-01 | T07B 删除旧Settings::ui及迁移启动load_report时，可同步删除仅供旧UI使用的egui导入、更新settings模块说明，并给仍保留兼容的load/read入口加带原因的dead_code标记；不改解析/校验/保存逻辑或原测试 | T07B申请、主代理批准 | T07B、T09 |
| 2027-01-01 | T07B 可在main::start_capture入口加layer非None时直接返回的最小守卫，覆盖托盘/全局热键经该入口发起截图的路径，避免模态期间触发背景截图；不得修改shell实现或其它OCR请求语义，附无状态改变的直接测试 | T07B申请、主代理批准 | T07B、T04B、T09 |
| 2027-01-01 | W4线程断开接线发现通用加载矩阵明确禁止Ready→Failed，新增EngineFailure::WorkerStopped及EnginePhase::worker_stopped专用领域事件；原16格转换矩阵与断言保持不变。T04A原任务代理只补状态模块与内联测试，T04B消费专用事件并核实返回值；现有worker.try_recv的Disconnected不等同探测所有线程异常退出，报告不得扩大保证 | 主代理、接口/OCR语义审计 | T04A、T04B、T09 |
| 2027-01-01 | T05 最小追加 onnx/paddle 两个 initialize_runtime 入口，复用原初始化成功缓存与失败重试，不新增依赖、不改推理；T04B 在模型文件校验后显式调用并仅将此处错误分类为 Runtime，其余模型构建错误分类为 LoadFailed。禁止按错误文字猜测，补独立子进程与真实模型验证 | 主代理、T04B 接线预检 | T05、T04B、T09 |
| 2027-01-01 | W4移除临时反馈占位后，允许T04B仅删除header.rs中的Placeholder/feedback_placeholder及其独有导入，以及action_bar.rs中仅被该占位构造的RetryLoad变体和main中对应失效分发；保留header/status_slot与正式操作栏布局、名称和动作。属于G4要求的过渡代码收口，不用allow(dead_code)或假引用保留 | T04B申请、主代理批准 | T04B、T03B、T06B、T09、独立审核 |
| 2027-01-01 | T04B统一PillModel.detail含多行，允许header::status_slot局部截断视觉详情以维持固定48高，完整信息仍在原Tooltip与AccessKit；新增Busy/Failed多行回归。420失败反馈不得挤走原生空白编辑入口，保留原几何断言并在反馈区或main接线内约束高度/允许滚动，不以仅换Ready夹具掩盖 | T04B申请、主代理批准 | T04B、T03B、独立审核、T09 |
| 2027-01-01 | G5 一致性审核发现键帽在组件内计算 Small 字号减 1；追加 theme::font_kbd(&egui::Style) -> FontId，将原有等宽字体与字号计算收回主题，保持默认 11 点及随 Small 样式调整的行为，并扩展原主题测试；不改变布局、依赖或 OCR 语义 | 一致性审核提出、主代理批准 | T01、T02、T09、最终验收 |
| 2027-01-01 | 最终实拍后用户反馈功能布局拥挤，并明确选择：截图识别、选择图片、复制全部直接显示，合并复制/合并断行/查找替换归入有名的“文字工具”菜单，历史与设置靠右，快捷键仅悬停提示；720/600 保持一排，420 分两排。覆盖原宽屏平铺和空更多菜单规则；动作名称、复制提示、选择取消、识别及历史语义不变。旧测试仅适配菜单查询与新布局期望，保留业务断言并补三档几何与菜单交互回归；空态保留原截图与选图入口但移除常驻键帽 | 用户明确选择、主代理登记 | T03B、T04B、T06B、T09、最终验收 |
