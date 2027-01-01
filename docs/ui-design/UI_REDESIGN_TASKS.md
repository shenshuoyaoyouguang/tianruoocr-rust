# 天若 OCR 桌面端 · UI 重设计实施任务拆解（10 项）

- 基线：`HEAD 34f3459` + 未跟踪的 `docs/ui-design/`（`preview.html`、`_shots/`）；文中行号基于当前工作树。
- 设计依据：`docs/ui-design/preview.html`（UI 重设计方案 v1.0）。注意其页脚引用的 `docs/ui-design/UI_DESIGN.md` 当前并不存在；`_shots/`（约 2.7 MB 设计切片截图）属于设计过程产物，不应入库。
- 每个任务均给出「目标范围 / 现状问题 / 预期改动 / 验收标准 / 优先级与复杂度」，并刻意按**文件与公共 API 边界**切分，使 10 项可分别排期、分别验收。

## 总览

| 编号 | 任务 | 主类型 | 优先级 | 复杂度 | 主要文件 |
|---|---|---|---|---|---|
| T1 | 设计令牌与全局视觉注入 | 代码结构 / 兼容 | P0 | M（1–2 人日） | `theme.rs`（新）、`main.rs` 启动段 |
| T2 | 通用组件库 `widgets/` | 代码结构 | P0 | L（2–3 人日） | `widgets/*`（新）、`main.rs` 一行 `mod` |
| T3 | 主窗口四段布局、断点与入口 | 接口适配 | P0 | L（2.5–3.5 人日） | `views/main_window.rs`（新）、`editor.rs`、`windows-platform/dialog.rs`（新） |
| T4 | OCR 生命周期状态机与结构化错误 | 错误处理 / 接口适配 | P0 | M–L（2 人日） | `state.rs`（新）、`views/feedback.rs`（新）、`main.rs` 192–360 |
| T5 | 可取消推理、阶段进度与热点缓冲优化 | 并发 / 性能 | P0 | L（2.5–3.5 人日） | `crates/core`、`crates/onnx`、`crates/paddle-ocr` |
| T6 | 结果契约升级与历史抽屉 | 接口适配 | P1 | L（2–3 人日） | `crates/core/src/lib.rs`、`views/history.rs`（新）、`main.rs` 120/315–353 |
| T7 | 设置/导入模态与配置兼容加固 | 兼容性 / 错误处理 | P1 | L（2–3 人日） | `settings.rs`、`legacy_config.rs`、`views/dialogs.rs`（新） |
| T8 | Windows 外壳重绘：框选浮层与托盘 | 兼容性（DPI）/ 平台 UI | P1 | L（2–2.5 人日） | `windows-platform/selection.rs`、`apps/desktop/src/shell.rs` |
| T9 | UI 回归测试基建与用例补充 | 测试 | P1 | M（1.5–2 人日） | `src/test_support.rs`（新）、`main.rs` 测试段、CI |
| T10 | 依赖迁移：ort 离线收敛与 ORT 1.32 | 依赖迁移 | P1 | M（1–2 人日，含真模型回归按 L） | `crates/onnx/Cargo.toml`、`Cargo.lock`、`tools/*.ps1`、CI |

复杂度口径：S ≤ 0.5 人日，M 1–2 人日，L 2–4 人日；人日为熟悉该代码库的工程师估计，不含 Windows 实机排队等待。

## 并行约定（保证"相互独立"）

1. **公共契约先冻结，再并行开发**：
   - 令牌命名（T1）：`theme::color::PRIMARY_600` 一类常量 + `theme::apply(&egui::Context)`，T2 起直接消费，不再自定色值。
   - 组件 API（T2）：`widgets::{buttons, status_pill, banner, toast, kbd}` 的公开签名；T3/T4/T6/T7 只调用，不改组件内部。
   - 取消与进度契约（T5）：`OcrWorker::cancel`、`OcrEvent`、`OcrError::Cancelled`；T4 的"取消识别"按钮只依赖该签名。
   - 结果指标（T6）：`OcrMetrics` 字段与 `Default` 实现；T5 不碰 `OcrResult`，T6 不碰取消逻辑。
   - 平台对话框辅助（T3）：`tianruo_windows_platform::{pick_image_file, pick_directory, reveal_in_explorer}`；T4 的「检查模型目录」、T7 的「浏览…」只调用这三个函数，不各自写 Win32。
2. **文件所有权**：`theme.rs` 归 T1；`widgets/` 归 T2；`views/main_window.rs` 归 T3；`views/feedback.rs` + `state.rs` 归 T4；`crates/{core,onnx,paddle-ocr}` 归 T5/T6（T5 管 worker/onnx/paddle 预处理与解码，T6 管 `OcrResult` 字段与 `paddle-ocr` 计时）；`views/history.rs` 归 T6；`views/dialogs.rs` + `settings.rs` + `legacy_config.rs` 归 T7；`windows-platform/{selection,window}.rs` + `shell.rs` + 托盘资产归 T8；测试基建归 T9；依赖清单与脚本归 T10。
3. **共享文件冲突点（仅这些）**：`main.rs` 的 `Desktop` 结构体字段与 `impl eframe::App` 由 T3/T4 依次改（建议先 T3 拆出视图、再 T4 接状态机）；`main.rs` 测试 helper（`harness_for`、`stub_engine`、`result_with_text`，main.rs:582–625）在 T6 加 `metrics` 字段时同步一次，随后由 T9 抽到 `src/test_support.rs`；`windows-platform/src/lib.rs` 的导出行由 T3/T7/T8 各追加，不改彼此函数。
4. **建议落地波次**：波次 1 = T1 → T2（设计系统底座，可并行但先冻结命名）；波次 2 = T3、T4、T5、T8、T10（互不阻塞，T4 与 T5 以契约并行）；波次 3 = T6、T7；波次 4 = T9（收口回归与基建）。

---

## T1 · 设计令牌与全局视觉注入

- **优先级 / 复杂度**：P0 · M（1–2 人日）
- **类型**：代码结构优化、兼容性保障（窗口规格与高 DPI）
- **目标模块 / 文件范围**
  - 新增 `apps/desktop/src/theme.rs`（令牌 + 安装函数 + 单测）
  - `apps/desktop/src/main.rs:21-42`（`main` 的窗口构建与启动闭包）、`Desktop::start`（main.rs:133-151）首帧注入钩子
  - `apps/desktop/src/main.rs:1-8` 增加 `mod theme;`
- **当前问题 / 迁移背景**
  - 设计稿 §02 要求所有色值/字号/间距/圆角/阴影集中定义在 `apps/desktop/src/theme.rs`，界面代码禁止魔法值。现状全仓库没有任何 `set_visuals` / `set_fonts` / `Style` 定制，界面跟随系统主题，可能整体呈默认暗色。
  - 窗口现状 620×420、最小 340×200（`main.rs:33-34`），与设计稿 720×520 / 最小 420×360 不一致；启动闭包直接丢弃了 `CreationContext`（`main.rs:40` 的 `|_|`），没有初始化时机。
  - 0.38.1 的 `eframe::App` 已拆成 `logic` 与 `ui`（`main.rs:441`、`main.rs:480`），首帧初始化不能依赖旧式 `update`。
- **预期改动**
  1. `theme.rs`：定义浅色 `Palette`（primary 50/100/200/300/500/600/700/800、neutral 0/50/200/300/400/500/600/900、语义 fg/bg/border/solid、`overlay_dim = rgba(15,23,42,0.55)`、`match = #FDE68A`、`match_current = #FCD34D`）与等价的深色令牌；提供 `Theme::{Light, Dark}` 枚举（v1 仅默认 Light，Dark 仅备数据与切换入口）。
  2. 同一模块定义排版与几何常量：字体层级（Display 20/28·600、Title 16/24·600、Section 13/20·600、Body 13/20·400、BodyStrong 13/20·500、Editor 15/26·400、Caption 12/18、Micro 11/16 等宽）、间距（4/8/12/16/24/32，窗口内边距 16、控件间距 8、分组 12、区块 20/24）、圆角（4/6/8/12/999）、阴影（Card `0 1 2 / 4%`、Toast `0 10 30 / 22%`、Dialog `0 28 64 / 30%`）。
  3. `theme::apply(ctx)`：写入 `Visuals`（`window_fill`、`panel_fill`、`extreme_bg_color`、`widgets.*`、`selection`、`hyperlink_color`）、`Spacing`（`item_spacing`、`button_padding`、`interact_size`）与 `TextStyle` 映射；字体上把 `Microsoft YaHei UI` 插到 Proportional 首位、`Cascadia Mono`/`Consolas` 插到 Monospace 首位，**不内嵌字体文件**，缺失时自动退回 `default_fonts`。
  4. `main`：`with_inner_size([720.0, 520.0])`、`with_min_inner_size([420.0, 360.0])`；在 `run_native` 闭包拿到 `CreationContext` 后立即 `theme::apply(cc.egui_ctx)`（不再用 `_` 丢弃）。窗口尺寸是逻辑点，由 egui 乘 `pixels_per_point`，不需手工乘 DPI（在注释中写明）。
- **验收标准**
  - [ ] `theme.rs` 单测：全部 hex 与设计稿一致；用 WCAG 2.1 相对亮度函数断言 `PRIMARY_600` 对白字 ≥ 4.5、`TEXT_PRIMARY/SECONDARY/TERTIARY` 对 `SURFACE`/`CANVAS` ≥ 4.5（或 ≥ 3 的大字/图形例外要在测试里注释来源）。
  - [ ] 单测：`Theme::Light`/`Dark` 两套 `Palette` 字段完整（`match` 穷举 + 无零值占位）。
  - [ ] `grep` 约束落地：`apps/desktop/src` 下除 `theme.rs` 外不出现 `Color32::from_rgb(` / `from_rgba_unmultiplied(` 的字面色值（允许 `Color32::WHITE/BLACK/TRANSPARENT` 及 `Color32::from_black_alpha` 等语义调用）；可在 T9 中固化为测试。
  - [ ] `cargo test -p tianruo-desktop --locked` 现有 48 个用例全绿（kittest harness 的 `allow_missing_glyphs` 契约不变）；`cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings` 通过。
  - [ ] 本地 `cargo run -p tianruo-desktop` 首帧即为浅色主题、默认 720×520，`Preferences` 中的系统暗色偏好不再影响界面。
- **独立性 / 依赖**：无前置，是全案第一步。T2 只依赖本任务冻结的常量命名；若两者并行，先把 `theme` 的常量清单写进任务说明再开工。

---

## T2 · 通用组件库 `widgets/`

- **优先级 / 复杂度**：P0 · L（2–3 人日）
- **类型**：代码结构优化（组件复用与 API 收敛）
- **目标模块 / 文件范围**
  - 新增 `apps/desktop/src/widgets/mod.rs`、`button.rs`、`feedback.rs`（StatusPill / AlertBanner / Toast）、`kbd.rs`、`tooltip.rs`
  - 组件级测试：`widgets/test_support.rs` 或各文件内 `#[cfg(test)]`
  - `apps/desktop/src/main.rs:1-8` 仅增加 `mod widgets;`
- **当前问题 / 迁移背景**
  - 设计稿 §05：14 个可复用组件，界面代码只调用语义化 API（如 `buttons::primary(ui, "复制全部")`、`banner::danger(ui, ..)`），不再在各处直接给 `egui::Button` 配色配尺寸。
  - 现状：`main.rs:485-518` 工具栏、`editor.rs:78-112` 查找栏、`main.rs:355-437` 三个 `egui::Window` 全部是裸控件；没有统一的禁用/悬停/焦点/按下态，没有 Tooltip 与无障碍名约定，`colored_label` 直接承担错误与警告（`main.rs:541-551`）。
  - 版本风险：`eframe/egui 0.38.1`（`apps/desktop/Cargo.toml:14`）使用 `CornerRadius`、`StrokeKind`、`Shadow { offset:[i8;2], blur:u8, spread:u8, color }`、`Frame::inner_margin` 等新 API；`egui_kittest 0.38.1` 只启用 `eframe` feature（`apps/desktop/Cargo.toml:24`），没有 `wgpu`/`snapshot`。
- **预期改动**
  1. **Button**：5 变体（Primary / Secondary / Ghost / Toggle）× 3 尺寸（lg 36、md 32、sm 28；高度与左右内边距按设计稿）；状态由 `Response` 驱动：悬停/按下取对应令牌、禁用降透明度、处理中显示静态感叹/省略文案且不接受点击、焦点态统一 2px `#93C5FD` 外环 offset 1。纯图标按钮强制账号 `AccessKit` 标签（`ui.ctx().accesskit` 或 `Response::widget_info` 设置 label）+ Tooltip，点击热区不小于 32×32。Primary 每个视图只允许一个（在文档与组件测试中约束）。
  2. **StatusPill**：5 种语义（就绪 / 正在识别… + 已用时 / 模型加载中… / 模型未加载 / 截图不可用）；支持完整与紧凑两种形态（紧凑只显示圆点 + 状态词，模型名放 Tooltip）。
  3. **AlertBanner**：4 语义（success / warning / danger / info）× 可选标题 / 说明 / 主次操作按钮 / 关闭按钮；说明区若为路径或长文本走等宽字体 + `ScrollArea::horizontal`，**不能把布局撑宽**。
  4. **Toast**：`ToastState` 持有当前文案与显示起点；`show(text)` 时覆盖旧 toast 并重置计时；绘制在底部居中（`Order::Foreground` 的 `Area`），1.8s 后自动消失并请求一次重绘；提供纯函数 `visible_at(now)` 以便无头测试不依赖真实等待。
  5. **Kbd**：11/16 等宽键帽（`Ctrl+Shift+F4`、`Esc`），用于主 CTA 内嵌与提示条。
  6. **Tooltip**：统一 400ms 悬停延迟与样式，避免各处自己拼 `on_hover_text`。
- **验收标准**
  - [ ] 每个组件至少有 1 个 `egui_kittest::Harness` 用例：能按文本或 `Role` 查询；禁用态 `accesskit_node().is_disabled()` 为真；点击触发回调（用 `AtomicUsize`/`bool` 断言）；Toggle 开/关两态可查。
  - [ ] Toast：`visible_at(now)` 单测覆盖 0s 可见、1.8s 边界、覆盖重置；渲染用例断言文案出现、重复 `show` 只剩 1 条。
  - [ ] 420px 宽容器内渲染带长路径（≥120 字符）的 AlertBanner：断言关闭按钮与操作按钮仍在给定 `max_rect` 内（`node.rect()`），无水平溢出。
  - [ ] 无障碍：遍历所有纯图标按钮，断言其 AccessKit 标签非空且与 Tooltip 文本一致。
  - [ ] 所有颜色/圆角/间距取自 `theme`；`widgets/` 内不出现字面色值（同 T1 的 grep 规则）。
  - [ ] `cargo test -p tianruo-desktop --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo fmt --all -- --check` 通过。
- **独立性 / 依赖**：依赖 T1 的令牌常量（不依赖 T1 的其它实现）；T3/T4/T6/T7 只消费本任务 API。组件内部不读取 `Desktop` 的任何状态。

---

## T3 · 主窗口四段布局、响应式断点与入口补齐

- **优先级 / 复杂度**：P0 · L（2.5–3.5 人日）
- **类型**：界面结构重构、接口适配（新增本地文件选择入口与平台辅助 API）
- **目标模块 / 文件范围**
  - 新增 `apps/desktop/src/views/mod.rs`、`apps/desktop/src/views/main_window.rs`：承接 `main.rs:480-557` 的 `ui()` 主体
  - `apps/desktop/src/main.rs`：`impl eframe::App::ui` 改为薄委托，保留 `logic()`（main.rs:441-478）
  - `apps/desktop/src/editor.rs:78-141`：编辑卡片空状态、结果标题行、查找栏升级
  - 新增 `crates/windows-platform/src/dialog.rs` 并在 `lib.rs` 导出 `pick_image_file` / `pick_directory` / `reveal_in_explorer`；`crates/windows-platform/Cargo.toml` 为已锁定的 `windows = 0.62.2` 增补 `Win32_System_Com`、`Win32_UI_Shell`、`Win32_UI_Shell_Common` 等最小 feature 集（不改版本）
- **当前问题 / 迁移背景**
  - 设计稿 §03/§06：主窗口四段结构（头部栏品牌 + 状态胶囊 → 操作栏主 CTA + 结果操作 + 面板开关 → 反馈区 Alert/进度 → 编辑卡片）；断点按**窗口逻辑宽度**判定：≥720 单行完整、560–719 紧凑（「更多 ⋯」）、<560（420 最小）收进「更多」且空状态按钮纵向堆叠；历史抽屉在 ≥720 并排（编辑区至少保留 340px），560–719 为覆盖层。
  - 现状：8 个控件挤在 `horizontal_wrapped`（`main.rs:485-518`）：截图识别、复制全部、合并复制、合并断行、查找替换、历史、设置、导入旧版参数，主次不分，340px 下折成 3 行；状态是一行普通 `label`（`main.rs:527`）；没有空状态、没有字数/行数、没有拖拽悬停高亮、没有「选择图片…」入口（`main.rs:456` 只读 `dropped_files`，图片只能拖入或截图）；查找栏常驻 `horizontal_wrapped` 且只有纯文本「未找到匹配项」（`editor.rs:81-111`），无计数、无命中高亮。
  - 平台层现状没有文件/目录对话框能力（`crates/windows-platform/src/lib.rs:3-17` 仅捕获/框选/DPI/窗口显隐），上一次设计记录里讨论过引入 `rfd`，此处明确改用已有 `windows` crate 的原生 COM 对话框，避免新增 `rfd` 及其异步/portal 依赖面。
- **预期改动**
  1. `views/main_window.rs`：`header`（「天若 OCR」+ 状态槽，槽位调用 T2/T4 提供的 StatusPill 状态值）、`action_bar`（按 `ui.available_width()` 走纯函数 `Breakpoint::{Wide, Medium, Narrow}`：≥720 / ≥560 / 其余）、`feedback_slot`（预留 `views::feedback::area` 调用点，T4 填充）、编辑卡片（`Frame` surface + border + radius 8）；`Desktop::ui` 只剩一行委托。`main.rs` 不再 `use` 任何具体控件。
  2. 拖拽悬停：在 `logic()` 里读取 `ctx.input(|i| i.raw.hovered_files)` 存为布尔状态，`ui` 在 hover 时整窗描边高亮（primary-100 边框 + primary-50 底色）；落点处理保持原 `mem::take(&mut dropped_files)` + `files.last()` 语义不变，不重复触发 OCR。
  3. 空状态：拖入图片或框选屏幕文字的图标 + 标题 + 一句说明 + 两个操作（主「截图识别」、次「选择图片…」）；窄断点纵向堆叠、说明最多两行；`editor.rs` 在文本为空且非识别中时渲染该空态；识别中保留旧文本的提示由 T4 状态决定。
  4. 「选择图片…」：点击调 `tianruo_windows_platform::pick_image_file(None)`，`Ok(Some(path))` 走既有 `Desktop::drop_image(path)`（复用解码、错误提示、generation 逻辑）；`Ok(None)` 静默返回；非 Windows 返回明确错误文案并禁用按钮。
  5. `editor.rs`：标题行「识别结果　96 字 · 4 行」（数据源是 T6 的 metrics，T6 未合入时先按 `text.lines()`/`chars()` 派生，T6 合入后替换为 metrics，保证 T3 可独立验收）；查找栏改为：查询框命中 warning 描边 + 右侧「未找到」、命中时显示等宽 `n / total` 计数、命中背景用 `TextEdit::layouter` 的 `LayoutJob` 背景色（`match` / `match_current`），只影响显示、不改文本与选区逻辑；窄断点查找栏换两行。
  6. `windows-platform/src/dialog.rs`：`CoInitializeEx` 容错（忽略"已初始化"）、`IFileOpenDialog` + `FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST`，过滤器 `PNG/JPEG (*.png;*.jpg;*.jpeg)`；`pick_directory` 用 `FOS_PICKFOLDERS`；`reveal_in_explorer(path)` 用 `explorer.exe /select,` 或 `SHOpenFolderAndSelectItems`。非 Windows 编译为返回 `OcrError::Backend("仅 Windows 支持")` 的桩，保持 `lib.rs` 导出签名稳定。
- **验收标准**
  - [ ] 断点纯函数单测：`Breakpoint::from_width(719.9)=Medium`、`720.0=Wide`、`560.0=Medium`、`559.9=Narrow`（含 `pixels_per_point=1.5` 下 480 逻辑点仍按逻辑宽度判定）。
  - [ ] kittest（沿用 `harness_for`，`apps/desktop/src/main.rs:582-586`）：`set_size(720,520)` 下主 CTA 含快捷键、状态胶囊完整文本、根级可查「复制全部」「合并断行」「查找替换」；`set_size(600,480)` 下这些结果操作不可在根级直接查到而「更多」（AccessKit 名称如「更多操作」）可查；`set_size(420,360)` 下空状态两个按钮存在；空状态下点「选择图片…」在非 Windows 环境给出禁用或说明，不 panic。
  - [ ] 悬停：构造 `hovered_files` 后整窗高亮状态为真（渲染层有可断言的标记或暴露纯函数），移开后恢复；现有拖放/连续拖放/过期结果用例（`main.rs:763`、`945`、`1016`）语义不变。
  - [ ] 查找：输入 query 命中后界面出现 `2 / 3` 计数；无结果时出现「未找到」且输入不丢焦点；`editor.rs` 现有 3 个单测与 `new_ocr_does_not_inherit_a_search_selection`、`merged_copy_matches_editor_without_changing_the_original` 保持通过。
  - [ ] 文案变化同步更新 `main.rs:560-1455` 测试里的查询字符串与 `capture_button_label()`（main.rs:572-580）。
  - [ ] `cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked`（本机无 Windows 工具链时在 Windows CI 验证）。
  - [ ] Windows 手测：选择 PNG/JPEG 进入与拖放一致的 OCR 流程；打开对话框后取消不产生任何错误；`pick_directory` 用于 T7；`reveal_in_explorer` 打开资源管理器并选中目标。
- **独立性 / 依赖**：消费 T1、T2；T4 的反馈区嵌入点、T6 的抽屉槽位与标题指标、T7 的对话框调用均由本任务预留接口，可并行开发后合入。`main.rs` 的字段改造与 T4 需按波次先后合并。

---

## T4 · OCR 生命周期状态机与结构化错误处理

- **优先级 / 复杂度**：P0 · M–L（约 2 人日）
- **类型**：错误处理、接口适配（状态机与反馈模型）
- **目标模块 / 文件范围**
  - 新增 `apps/desktop/src/state.rs`：`EngineState` / `EngineFailure` / 生命周期转换（尽量纯逻辑、不依赖 egui）
  - 新增 `apps/desktop/src/views/feedback.rs`：状态胶囊、AlertBanner、进度条与错误详情的呈现
  - `apps/desktop/src/main.rs:44-238`（`Engine`、`check_model_files`、`EngineState`、`load_engine`、`poll_engine`、`engine_failed`）、`main.rs:240-360`（`begin_request`/`receive`）、`main.rs:98-131`（字段）
  - `views/main_window.rs` 中的 feedback 槽位（与 T3 协调）
- **当前问题 / 迁移背景**
  - 设计稿 §03 E 与 §05：错误必须有标题、说明与操作（「重试加载模型」「检查模型目录」）；模型缺失要逐条列出 3 个必需文件路径并用等宽滚动区承载，不能撑开布局；识别失败、未识别到文字、模型未加载是不同形态；「识别中」要保留上一份文本直到新结果返回，并提供「取消识别」。
  - 现状：`error: Option<String>`（main.rs:129）把所有情形混成一个字符串——读图失败、截图失败、空结果（main.rs:330-333 把空文本写成 `error = "未识别到文字"`）、后端错误；`colored_label` 直接渲染多行路径（main.rs:550-552）；`check_model_files` 只返回拼接后的单个字符串（main.rs:50-77）；`load_engine` 只在 `Failed` 状态才执行（main.rs:175-177），设置里改档位/目录/线程必须重启；重试按钮只有一个，没有「检查模型目录」；复制成功没有任何回执。
- **预期改动**
  1. `state.rs`：
     - `EngineState::{ Loading, Reloading { previous: Box<EngineState>? }, Ready(Engine), Failed(EngineFailure) }`，或保持 `Loading/Reloading/Ready/Failed` 并在 `Reloading` 期间保留上一份文本；转换函数 `on_engine_loaded`、`on_engine_failed`、`request_reload` 全部可单测。
     - `EngineFailure::{ ModelMissing { root, missing: Vec<PathBuf> }, Runtime { detail }, LoadFailed { detail } }`；`check_model_files` 改为返回缺失列表（`Err(Vec<PathBuf>)` 或结构），保留根因文案供详情区展示，不再把多行路径塞进 `OcrError` 字符串。
     - `Outcome::{ Success(OcrResult), Empty { generation }, Failure { generation, error: OcrError }, Cancelled { generation } }` 或等价的接收判定：空结果不再借用 `error` 字段，改为明确的「未识别到文字」反馈态，同时保留旧文本且不写历史。
     - `Toast` 状态（T2 的 `ToastState`）挂到 `Desktop`，复制路径统一走 `copy_with_toast(text, label)`：真正调用 `ctx.copy_text`，并 `toast.show(format!("已复制 {} 个字符", text.chars().count()))`。
  2. `views/feedback.rs`：
     - 就绪/加载中/识别中/模型未加载/截图不可用 → T2 `StatusPill`；识别中显示 2px 进度条（不定长或按 T5 的阶段事件，T5 未合入时以动效/已用时兜底）与「取消识别」按钮。
     - 模型未加载 → `AlertBanner`（danger）：标题「模型文件缺失，无法开始识别」，说明「请检查模型目录，或确认下列文件存在且可访问：」+ 等宽滚动路径列表（每个缺失文件一行）+ 操作「重试加载模型」（调用 `reload_engine`）与「检查模型目录」（调用 `platform::reveal_in_explorer(root)`）。
     - 识别失败 → danger banner：标题「识别失败」，说明「识别引擎返回错误，已有文本未受影响。可重试或更换图片。」+ 可展开「查看详情」（等宽文本）与「重试」（重发最近一次请求时复用既有 generation 递增规则）。
     - 空结果 → info/warning banner：标题「未识别到文字」，说明「选区中可能没有清晰文字，或文字过小。请调整选区后重试。」；不显示为红色错误。
     - 热键冲突、DPI 不可用等 warning 同样收进 banner；
     - 所有 banner 用 T2 的可选关闭与操作能力。
  3. `main.rs`：`load_engine` 拆为 `reload_engine`（允许从 `Ready`/`Failed` 进入 `Reloading`，新线程加载成功后替换 `Engine`，旧 `OcrWorker` 用 `shutdown()` 在后台线程关闭或尽快 drop，保证任一时刻至多一个活跃推理线程；加载期间 `queued_drop` 只保留最后一条的既有语义保持），`cancel_ocr()` 先只清 `pending` 并置状态回就绪，T5 合入后改为调用 `worker.cancel(generation)`；移除 `error: Option<String>` 字段。
- **验收标准**
  - [ ] `state.rs` 单测覆盖转换表：`Loading→Ready`、`Loading→Failed`、`Failed→Reloading→Ready/Failed`、`Ready→Reloading→Ready`（旧文本保留）；`Reloading` 期间到达的旧 generation 结果被丢弃；空结果/取消/失败三态互斥。
  - [ ] 临时目录缺失文件构造：缺失 `det` 与 `rec/inference.yml` 时界面同时列出两条路径，Alert 的两个操作按钮可查；点击「重试加载模型」后进入 `Loading/Reloading` 且 stub backend 加载计数 +1（现有 `model_load_failure_shows_error_and_disables_actions`、`blocked_load_allows_edit_and_repaint_then_retries_with_new_settings` 更新后覆盖）。
  - [ ] 空结果：不出现 danger 颜色/「识别失败」，出现「未识别到文字」，旧文本保留，历史不新增（更新 `empty_ocr_result_reports_no_text`）。
  - [ ] 后端错误：出现「识别失败」+ 可展开详情，旧文本保留（更新 `backend_failure_is_shown_and_keeps_existing_text`）。
  - [ ] 复制全部 / 合并复制后出现「已复制 N 个字符」toast，且剪贴板命令只发一次（扩展 `click_and_collect_copy`，main.rs:695-705）。
  - [ ] 热重载：`Ready` 状态下触发重载成功后，新的一次 OCR 结果由新引擎返回；旧 worker 已释放（mock backend 的 `Drop` 计数或线程名断言）。
  - [ ] `cargo test -p tianruo-desktop --locked` 全绿；`clippy -D warnings` 通过。
- **独立性 / 依赖**：消费 T1、T2、T3 的槽位与平台 `reveal_in_explorer`；「取消识别」以 T5 的 `OcrWorker::cancel` 契约为界（T5 未合入时按钮先清 pending 并保留文本，合入后一行切换）；`OcrMetrics` 属于 T6，进度条与耗时在本任务中不依赖 metrics 也能显示。

---

## T5 · 并发与性能：可取消推理、阶段进度与热点缓冲优化

- **优先级 / 复杂度**：P0 · L（2.5–3.5 人日）
- **类型**：并发与性能改进
- **目标模块 / 文件范围**
  - `crates/core/src/lib.rs`（`OcrBackend`、`OcrError`、新增 `OcrEvent`/`OcrCancellation` 等）、`crates/core/src/worker.rs`（`OcrWorker`：取消 + 进度通道）
  - `crates/onnx/src/lib.rs:172-211`（`infer`/`with_first_output`/`run` 接入可终止的运行选项）
  - `crates/paddle-ocr/src/lib.rs:159-185`（`recognize` 阶段回调/取消检查）、`188-199`（`bgr` 整图重建）、`300-313`（CTC 解码）、`crates/paddle-ocr/src/detect.rs:25`（每次 11 MB 级 `vec![0.; 3*w*h]` 分配）
  - `apps/desktop/src/main.rs:240-313`（请求提交、`Desktop::cancel_ocr`，不涉及绘制）
  - `crates/paddle-ocr/examples/benchmark.rs`（阶段耗时输出）
- **当前问题 / 迁移背景**
  - 设计稿「识别中」需要 2px 进度条、状态胶囊计时与「取消识别」；现状 `OcrBackend::recognize(&mut self, &OcrRequest)` 没有取消与进度通道（`crates/core/src/lib.rs:167-173` 附近），`OcrWorker::submit` 只能覆盖**排队中**的任务，**正在执行的推理必须跑完**（`crates/core/src/worker.rs:55-70`、`128-174`），`shutdown` 会阻塞 join（`worker.rs:95-102`）。
  - 底层能力已经具备但未接入：`ort 2.0.0-rc.15` 提供 `RunOptions` 的 terminate 标志与 `Session::run_with_options`（以锁定版本的实际 API 为准）；`crates/onnx/src/lib.rs:172-181` 的 `infer` 仍是 `self.0.run(ort::inputs![input])`。
  - 性能热点：`bgr()` 为整图 `RgbImage::from_fn` 重建（`crates/paddle-ocr/src/lib.rs:188-199`），`detect.rs:25` 每次推理分配 `vec![0.; 3*w*h]`（960 级约 11 MB），检测归一化又逐像素重采样（`detect.rs:25-36`），CTC `decode` 每步扫描类别并拼接 `String`（`paddle-ocr/src/lib.rs:300-313`）。
- **预期改动**
  1. **契约（冻结后供 T4 调用）**：
     - `OcrWorker::cancel(&self, generation: Generation) -> bool`（或 `cancel_current`）；被取消请求的结果以 `OcrError::Cancelled` 或独立 `OcrEvent::Cancelled` 返回，UI 不写入文本、不写历史、不弹错误。给出默认实现，使现有只实现 `recognize` 的测试 stub（如 `main.rs:601-625` 的 `stub_engine`）无需改动即可编译。
     - `OcrBackend` 新增可取消入口（如 `fn recognize_with(&mut self, request: &OcrRequest, control: &OcrControl<'_>) -> Result<OcrResult, OcrError> { self.recognize(request) }`），`OcrControl` 提供 `is_cancelled()` 与 `report(OcrEvent)`；`OcrEvent::{ Stage(OcrStage), Detecting, Recognizing { index, total } }`。
     - worker 到 UI 的通道扩为 `try_recv() -> Result<OcrUpdate, _>` 或新增 `try_recv_event()`，保持 `try_recv` 兼容或一次性更新调用点；latest-only 语义不变（旧 generation 结果丢弃）。
  2. `crates/onnx`：`OcrSession` 增加带取消令牌的推理入口（`with_options`/共享 `RunOptions`），`infer` 在运行前将取消标志同步到 ort RunOptions；terminate 产生的错误映射为 `OcrError::Cancelled` 而不是普通 `Backend` 错误；保留无取消调用路径的签名不变。
  3. `crates/paddle-ocr`：
     - `recognize_with`：检测前、每个 crop 前检查取消并立即返回；`report` 发出 `Detecting` / `Recognizing { index, total }`，让 UI 能显示真实进度。
     - 缓冲复用：把检测归一化缓冲、crop 输入 `Vec<f32>`、识别输入缓冲提升为 `PaddleOcr` 的字段并按需 `resize`（不做每帧新分配）；在可行时由 `ImageInput` 直接归一化到 NCHW，消除 `bgr()` 的整图 `RgbImage` 重建（不可行则至少复用其缓冲）；CTC 解码做容量预估（`String::with_capacity`）与逐块迭代。
     - 结果与现有实现逐字节一致：不改动检测阈值/后处理/阅读顺序语义。
  4. `Desktop`：`cancel_ocr()` 对 `pending` 的 generation 调 `worker.cancel(gen)`，清 `pending`，状态回就绪；迟到结果（`Cancelled`/旧 generation）按丢弃规则处理。
  5. `benchmark.rs`：输出 JSON 增加 `detect_ms`、`recognize_ms`（保留现有字段兼容），用于前后对比记录到 `benchmarks/`。
- **验收标准**
  - [ ] `crates/core` 单测：可取消 stub backend 在收到 cancel 后在下一个检查点返回 `Cancelled`；worker 在后台任务阻塞时调用 `cancel`，测试在 200 ms 内观察到取消完成（用 `recv_timeout`，不使用脆弱的 sleep 断言）；取消后提交的新 generation 正常执行；现有 generation/latest-only/shutdown 测试全部通过。
  - [ ] `crates/onnx`：测试覆盖取消令牌已置位时推理前直接返回取消（不启动执行）；错误映射不再落到普通推理错误；若提供 ignored 真模型用例，可在长时间会话中终止并快速返回且后续请求仍可执行。
  - [ ] `crates/paddle-ocr`：现有 26 个测试全部通过（含 detect 的几何与后处理、`decode`、`official` ignored 测试在有模型时通过）；`recognize_with` 的进度序列断言（`Detecting` 后 `Recognizing` 的 `total` 等于检测框数且 `index` 单调）。
  - [ ] 数值一致性：同一 fixture 上，优化前后 `OcrResult` 文本与块顺序一致（可用 `cargo test -p tianruo-paddle-ocr --test official -- --ignored` 与桌面 `recognize_dropped_fixture` 验证）。
  - [ ] 性能记录：同机、同模型（small）、同输入下 `benchmark.rs` 前后各跑 ≥7 次，p50/p95 与阶段耗时写入 `benchmarks/`（或任务 PR 说明）；检测归一化缓冲分配次数下降可由代码审查或计数器断言。
  - [ ] `cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked` 通过。
- **独立性 / 依赖**：核心改动只在 `crates/core`、`crates/onnx`、`crates/paddle-ocr` 与 `main.rs` 的 `cancel_ocr`；不依赖 T1–T4 即可开发与验收。与 T4 通过冻结的 `cancel`/`OcrEvent` 契约对接；与 T6 约定 T5 不修改 `OcrResult` 字段。

---

## T6 · 识别结果契约升级与历史抽屉

- **优先级 / 复杂度**：P1 · L（2–3 人日）
- **类型**：接口适配、数据模型与界面（历史数据不再只有字符串）
- **目标模块 / 文件范围**
  - `crates/core/src/lib.rs:70-95`（`TextBlock`/`OcrResult` 增加 `OcrMetrics` 与 `Default`）
  - `crates/paddle-ocr/src/lib.rs`（`recognize` 中 `Instant` 计时、按字符数加权置信度、文本行数统计）
  - `apps/desktop/src/main.rs:315-353`（`receive`、`trim_history`）、`120-121`（`history` 字段）
  - 新增 `apps/desktop/src/views/history.rs`（288px 抽屉 + 条目卡片 + 相对/绝对时间格式化纯函数与单测）
  - `crates/windows-platform/src/lib.rs` 增加 `local_now()`（Windows `GetLocalTime`，复用 `windows = 0.62.2` 并按其编译需要补最小 feature；非 Windows 返回 UTC），供历史条目记录本地时间
  - `main.rs:615-625`、`878`、`1046-1051` 等测试构造点同步更新
- **当前问题 / 迁移背景**
  - 设计稿 C：历史是右侧 288px 停靠抽屉，不遮挡编辑区（560–719 变为覆盖层，宽 `min(288, 窗口宽 − 32)`）；每条显示两行摘要、相对时间（刚刚 / 14:32 / 昨天 17:45）、字数、耗时，以及「复制」「载入编辑」；底部「仅本次会话保留」与「调整条数」；编辑区标题显示「96 字 · 4 行 · 识别耗时 0.72 s」。
  - 现状：`history: VecDeque<String>` 只有纯文本（main.rs:120），不记时间、字数、耗时；历史是可与设置/导入同时打开的 380px 浮窗（main.rs:416-436）；`OcrResult { generation, blocks }`（`crates/core/src/lib.rs:78-82`）没有耗时或派生指标；`receive` 里把整串文本 clone 进历史（main.rs:337）。
- **预期改动**
  1. `core`：新增 `OcrMetrics`（建议字段：`total_ms`、`detect_ms`、`recognize_ms`，`blocks`、`chars`、`lines`，`confidence: Option<f32>`（按字符数加权的块平均置信度）），实现 `Default`（全 0 / `None`）；`OcrResult` 增加 `metrics: OcrMetrics`。构造点一次性更新：`crates/core/src/lib.rs` 测试、`crates/core/src/worker.rs` 测试（约 192、306 行）、`crates/paddle-ocr/src/lib.rs:181`、`apps/desktop/src/main.rs` 的测试 helper（`result_with_text` 等）。
  2. `paddle-ocr`：`recognize` 记录 `detect_ms`/`recognize_ms`/`total_ms`（`Instant::now()`，毫秒取整规则明确：四舍五入或截断，测试固定）；`chars` 按 Unicode 标量 `chars().count()`，`lines` 按与 `merge_lines` 一致的行定义（空结果 0 行）。
  3. `main.rs`：`HistoryEntry { text: Arc<str>, metrics: OcrMetrics, at: LocalStamp, label: String? }`，`history: VecDeque<HistoryEntry>`；`receive` 成功后写入（`lines`/`chars` 来自 metrics），`trim_history` 按设置上限保留最新；「载入编辑」把文本写回编辑区并重置查找/选区、清 `pending`（遵循"手工编辑/载入即取消 pending"的既有规则，main.rs:171 注释），文案保留当前结果指标；「调整条数」跳转设置「数据」分组（T7 落地前可先滚动到设置窗）。
  4. `views/history.rs`：抽屉渲染（宽 288，≥720 并排；更窄时为覆盖层），条目卡片含截断摘要、`format_relative(now, at)`（刚刚 <60s、`HH:MM` 当天、`昨天 HH:MM`、`MM-DD` 更早）、`N 字`、`0.72 s`、复制/载入编辑按钮（图标带 Tooltip 与 AccessKit 名）、底部说明；抽屉开合由布局状态控制，与 T7 的 `Layer` 互斥枚举协调（历史属于非模态面板，设置/导入模态打开时历史可保留但不可交互，或按设计稿"同一时刻只允许一个次级层"关闭历史——**明确选择后者**：打开设置/导入时关闭历史，打开历史不关闭模态仅禁用入口，由 T7 的 `Layer` 统一实现）。
- **验收标准**
  - [ ] `core` 单测：metrics 的 `chars`/`lines` 与 `OcrResult::text()`、`merge_lines` 的定义一致（含空结果 `lines == 0`、全角/emoji 按 `chars()` 计数）；`confidence` 加权示例断言；`OcrResult` 仍可只由 `generation+blocks+Default` 构造（`..Default::default()` 或显式 `metrics`）。
  - [ ] 全 workspace 测试通过：构造点全部更新后，`cargo test --workspace --locked` 绿灯；`official` ignored 测试有模型时通过。
  - [ ] `paddle-ocr` 单测：stub 模型/短输入下 `total_ms >= detect_ms + recognize_ms`（允许计时取整误差）；`metrics.chars` 与 `text.chars().count()` 相等。
  - [ ] 格式化纯函数单测：`format_relative` 覆盖刚刚 / 当天 / 昨天 / 跨月 / 跨年；耗时格式 `0.72 s`（`<1s` 两位小数、`>=1s` 一位或整秒规则固定并测试）。
  - [ ] kittest：识别完成后编辑区标题出现「N 字 · M 行」与耗时（用带 metrics 的 stub 结果构造）；历史抽屉打开后条目显示时间、字数、耗时；点「载入编辑」文本替换且清查找；点「复制」产生剪贴板命令与「已复制 N 个字符」toast；「清空」后条目消失；上限为 3 时连续 5 次识别只保留最新 3 条（扩展 `history_keeps_twenty_successful_snapshots_and_ignores_invalid_results`，main.rs:1061）。
  - [ ] 布局：`set_size(720,520)` 打开抽屉时断言抽屉宽 288 且编辑区宽度 ≥ 340；`set_size(600,480)` 时抽屉为覆盖层且宽 ≤ `min(288, 600-32)`。
  - [ ] `cargo test -p tianruo-desktop --locked`、`clippy -D warnings`、`cargo check --target x86_64-pc-windows-msvc --all-targets --locked` 通过。
- **独立性 / 依赖**：消费 T1、T2 与 T3 的抽屉槽位；与 T5 以"T5 不修改 `OcrResult`"为界；T7 的 `Layer` 互斥枚举为共享契约（若 T7 未合入，本任务先保留既有 `show_*` 布尔字段并在合入时切换）。

---

## T7 · 设置 / 导入模态与配置兼容加固

- **优先级 / 复杂度**：P1 · L（2–3 人日）
- **类型**：兼容性保障、错误处理、界面（次级层统一为模态与 Docked 抽屉）
- **目标模块 / 文件范围**
  - `apps/desktop/src/settings.rs`（UI 部分 169-205 重写；`load`/`read`/`save`/`validate` 加固）
  - `apps/desktop/src/legacy_config.rs`（编码兼容、错误文案、对比数据 `Preview`）
  - 新增 `apps/desktop/src/views/dialogs.rs`（480px 模态骨架、设置表单与导入对比卡）
  - `apps/desktop/src/main.rs:355-415`（旧 `windows()` 中的设置/导入窗口）、`121-128`（`show_*` 布尔 → `Layer` 枚举）、`138-144`（读取设置失败的启动分支）、`settings_status`
  - 对话框/目录/资源管理器辅助复用 T3 的 `windows-platform` 函数
- **当前问题 / 迁移背景**
  - 设计稿 F/G：设置改为 480px 分组模态：标签 108px 定宽 + 控件自适应，三段内容（识别引擎 / 输出 / 数据，底部高级入口），字段就近给帮助与「需重启」标记，底栏固定（状态「已保存，重启后生效」+ 恢复默认 / 取消 / 保存设置），有脏数据提示；导入旧版 OCR2 参数沿用同一模态骨架与 480px 宽度，用 key-value 对比卡展示差异（0→4000 标注「已调整为上限」），只读且只应用当前会话。
  - 现状：设置是 380px 的普通 `egui::Window`（main.rs:356-360 + `settings.rs:169-205`），单列一锅排，`settings.rs:185` 只有一句固定文案「模型和线程设置重启生效」；导入是 420px 窗口（main.rs:362-415），状态是 `&'static str`（legacy_config.rs:99），无差异卡；`show_history` / `show_settings` / `show_legacy_import` 三个独立布尔（main.rs:121-128、515-517），三个窗口可同时打开互相遮挡。
  - 兼容性缺口：`legacy_config.rs:78` 用 `read_to_string` 只接受 UTF-8，带 BOM 的 UTF-16 LE/BE `my.Config` 直接报「无法读取」；`settings.ini`（`settings.rs:37-47`）无版本号，任一非法值导致整个文件读取失败并强制弹设置窗（main.rs:138-144），没有逐项回退、不保留损坏备份。
- **预期改动**
  1. **层级管理**：`Layer::{ None, Settings, Import }`（历史抽屉由 T6 管理，打开设置/导入时自动关闭历史；设置与导入互斥）；提供 `open_settings`/`open_import`/`close_layer` 纯函数 + 单测。
  2. **模态骨架**：`views/dialogs.rs` 用 egui 0.38 的 `Modal`（含遮罩）或 `Order::Foreground` 自绘；宽 480，窄断点（<560）为窗口宽 − 24、表单行改为上下布局；标题栏 + 可滚动内容 + 固定底栏；Esc 关闭、`取消` 丢弃未保存修改、点击遮罩不关闭以防误触（在测试中固化此行为）。
  3. **设置表单**（继续用既有 `settings::Settings` 结构，只改呈现与校验）：
     - 识别引擎：SegmentedControl（轻量 tiny / 均衡 small / 精准 medium + 说明随档位切换）；模型目录输入框 + 「浏览…」（`pick_directory`）+ 帮助（默认 exe 旁 `models/`，`TIANRUO_PADDLE_MODELS` 优先）；CPU 线程数数字框（0–256，0 = 自动按物理核）；这三项标「需重启」。
     - 输出：自动复制、自动复制追加换行、识别后自动合并断行（Switch）；数据：历史保留条数 1–1000（数字框 + 说明「仅本次会话」）；高级：「从旧版天若 OCR 导入检测参数…」入口（切到 Import 层）。
     - 底栏：左侧状态/脏数据提示（`dirty = draft != saved`），右侧恢复默认 / 取消 / 保存设置；保存时做字段级校验，非法值就地显示错误并保持模态打开，不写盘；保存成功写盘、更新基线、显示「已保存，重启后生效」并在需要时触发历史 trim。
  4. **导入模态**：路径输入 + 浏览 + 「读取并预览」；对比卡展示 4 项（`maxSideLen` / `boxScoreThresh` / `boxThresh` / `unClipRatio`）的旧值、应用后值、标识「已调整为上限」的 `0→4000`；错误（文件不存在、非 XML、字段非法）在输入框下方就地显示具体原因；「应用到当前会话」后关闭并给出 toast「已应用旧版检测参数（仅本次会话）」；不修改源文件与已保存设置。
  5. **配置兼容**：
     - `legacy_config`：按字节读入后检测 BOM——UTF-8 BOM 去除、UTF-16 LE/BE（`FF FE` / `FE FF`）用 `decode_utf16` 解码；无 BOM 但非合法 UTF-8 时返回明确的编码错误；解析仍走 roxmltree、1 MiB 上限、`<OCR2>` 大小写精确匹配与既有的逗号小数/重复键/缺值/NaN 拒绝逻辑保持不变。
     - `settings.ini`：新增 `version=` 键（缺省视为旧格式并兼容读入），未来版本号只警告不丢数据；解析改为逐项容错——单值非法时该项回退默认并收集 warnings（由设置模态展示），不再让整文件失效；读取到损坏/解析失败的文件时先复制为 `settings.ini.bak` 再回退默认；写入仍保持临时文件 + rename 的原子方式（settings.rs:116-142）。
- **验收标准**
  - [ ] `settings.rs` 单测：round-trip 保持；未知键忽略；缺失 `version` 正常迁移；单个非法值只回退该项并产出一条 warning；损坏文件生成 `.bak` 备份；`validate` 边界（线程 0/256/257、历史 0/1/1000/1001、目录含 `=`/换行等）；`dirty` 计算正确。
  - [ ] `legacy_config.rs` 单测：同一份 XML 分别以 UTF-8、UTF-8 BOM、UTF-16 LE、UTF-16 BE 编码读入，解析结果一致；非法字节流报明确编码错误；对比数据包含 0→4000 的 adjusted 标记；现有 9 个单测继续通过。
  - [ ] kittest：修改设置后点「取消」不写盘且再次打开恢复原值；修改后「保存设置」写盘、状态文本更新并出现 toast；设置打开时点「导入」只剩一个模态可见（断言另一模态节点查询不到）；按 Esc 关闭；`set_size(420,360)` 下表单为上下布局（断言标签与控件的 `rect` 纵向关系）；历史上限保存后历史立即裁到新上限。
  - [ ] 设置路径可注入（或使用临时目录）以避免测试污染真实 `%APPDATA%/TianruoOCR/settings.ini`（现有测试已用显式路径的，保持同一策略）。
  - [ ] `cargo test -p tianruo-desktop --locked`、`clippy -D warnings`、`cargo check --target x86_64-pc-windows-msvc --all-targets --locked` 通过；Windows 手测浏览目录/取消对话框、保存重启后生效提示、旧版 my.Config（含一份 UTF-16 真实样例）导入。
- **独立性 / 依赖**：消费 T1、T2、T3 的模态/控件/平台函数；与 T6 通过 `Layer` 互斥与历史 trim 回调对接（两任务对 `Layer` 定义需先冻结同一枚举，可各写单测）；不依赖 T4/T5/T8。

---

## T8 · Windows 平台外壳重绘：全屏框选浮层与托盘

- **优先级 / 复杂度**：P1 · L（2–2.5 人日，含 Windows 实机走查）
- **类型**：平台 UI、兼容性保障（混合 DPI／负坐标多屏）、测试补充（纯函数）
- **目标模块 / 文件范围**
  - `crates/windows-platform/src/selection.rs:208-249`（`paint_selection` 与窗口样式）
  - `crates/windows-platform/src/lib.rs`（导出新增纯函数与辅助）、`window.rs`（`GetDpiForMonitor` 封装）
  - `apps/desktop/src/shell.rs:72-130`（托盘图标/菜单/热键后重建）、`apps/desktop/tray.png`（替换为多尺寸资产，如 `apps/desktop/assets/tray/tray_{16,20,24,32,48}.png`）
  - 可选：`tools/smoke/desktop-smoke.ps1` 中断言提示条/尺寸标签的等待条件
- **当前问题 / 迁移背景**
  - 设计稿 H：浮层选区外 55% 压暗（`rgba(15,23,42,.55)`）、2px 品牌色 `#2563EB` 描边、实时尺寸标签（按 DPI 物理→逻辑换算：570×138@150% 显示 380×92）、顶部提示条（拖动鼠标框选要识别的文字 · 松开识别 · Esc 或右键取消）。
  - 现状：`paint_selection` 只是把内存 DC 的整屏图 `BitBlt` 到脏区再对选区画 1px 黑+白 `FrameRect`（`selection.rs:208-249`），无压暗、无标签、无提示；DPI 方面只有进程级 `SetProcessDpiAwarenessContext(PER_MONITOR_V2)`（`window.rs:18` 附近），没有任何 `GetDpiForMonitor` 调用，无法按屏换算。
  - 设计稿 I：托盘菜单为标题「天若 OCR · 就绪」+「截图识别 Ctrl+Shift+F4」+ 显示主窗口 / 隐藏到托盘 + 退出，tooltip 语义化，图标 16/20/24/32/48 多尺寸，双击 = 截图识别；现状图标是单张 32×32 `tray.png`（`shell.rs:73-75`），菜单只有「显示/隐藏/退出」（`shell.rs:77-79`），双击事件已存在（`shell.rs:158`）；`capture_label()` 能生成含快捷键的文案，但 `Shell::start()` 早于热键启用（`main.rs:204-207`），菜单构建时拿不到最终快捷键。
- **预期改动**
  1. **浮层绘制**（`selection.rs`）：
     - 保留从内存 DC 裁剪原图送 OCR 的路径不变（压暗只能画在窗口表面，绝不能再次 `BitBlt` 压暗后的屏幕）。
     - `WM_PAINT`：先拷背景，再用 `AlphaBlend`（`SourceConstantAlpha = 140`，`AC_SRC_OVER`）在选区外四个矩形压暗；选区描边用 2px 实心 `CreatePen(PS_SOLID, 2, RGB(0x25,0x63,0xEB))` 的空心 `Rectangle`（或双像素 `FrameRect`）；
     - 尺寸标签：光标旁/选区角上绘制小底板 + 白字文本（`CreateFontW` 用逻辑字号按锚点屏 DPI 放大），文本由 `logical_size(phys_w, phys_h, dpi)` 生成 `{w} × {h}`，位置随选区与屏幕边界自动翻转不越界；顶部提示条居中绘制（深色半透明底 + 白字「拖动鼠标框选要识别的文字　松开识别　Esc / 右键 取消」）。
     - GDI 资源：pen/brush/font 缓存在窗口状态中，选区变化只重绘不重建，窗口销毁时统一 `DeleteObject`；避免每次 `WM_MOUSEMOVE` `CreateFontW` 造成句柄泄漏。
  2. **DPI 纯逻辑**：`lib.rs`（或 `selection.rs` 非 `cfg(windows)` 部分）新增 `logical_size(px_w, px_h, dpi) -> (u32, u32)`（`round(px * 96 / dpi)`，并断言最小 1）、`dpi_at_point(x, y)` 的判定结果仅通过 `MonitorFromPoint(MONITOR_DEFAULTTONEAREST)` + `GetDpiForMonitor(MDT_EFFECTIVE_DPI)` 获取；标签换算使用"选区锚点/光标所在屏"的 DPI，并在跨屏拖动时变化；现有 `lib.rs:163-271` 的几何单测样式沿用。
  3. **托盘**（`shell.rs` + 资产）：
     - 以设计主色 `#2563EB` 重绘托盘图标并导出 16/20/24/32/48 五个尺寸 PNG（内嵌 `include_bytes!`），`tray-icon` 的 `Icon::from_rgba` 按当前系统/窗口 DPI 选最接近尺寸；DPI 变化或 `TaskbarCreated` 后重新设置图标（托盘重建）。
     - 菜单模型抽为纯函数 `menu_model(status: &str, hotkey: Option<&str>, visible: bool) -> MenuModel`：标题行（disabled `MenuItem`：「天若 OCR · 就绪/识别中…/模型未加载」）、「截图识别（Ctrl+Shift+F4）」（依据 `capture_label()` 的结果生成，热键冲突时标注「快捷键不可用」并保留可点击）、「显示主窗口」/「隐藏到托盘」（按 `visible` 互斥显示）、「退出」；`Shell::enable_hotkey()` 成功后重建菜单，`poll_shell` 收到显隐变化后刷新互斥项；tooltip 带状态词；双击仍走截图识别。
     - `Desktop` 状态变化（就绪/识别中/失败）通过新增 `Shell::set_status(&str)` 同步给标题行与 tooltip（仅 Windows，非 Windows 为空实现）。
- **验收标准**
  - [ ] 纯函数单测（在任意平台可跑）：`logical_size(570,138,144) == (380,92)`、`logical_size(96,96,96) == (96,96)`、`logical_size(1,1,144)` 的取整边界；`label_placement` 覆盖右下默认、贴近右/下边界翻转、越界钳制四类；`menu_model` 覆盖就绪/识别中、热键可用/不可用、可见/隐藏下的条目集合与文案；现有 `route` 测试（`shell.rs:195-233`）与几何测试保持通过。
  - [ ] `cargo test -p tianruo-windows-platform -p tianruo-desktop --locked`、`cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked`、Windows 原生 `cargo build --release --workspace --locked` 通过。
  - [ ] Windows 10 与 11 实机按 `HANDOFF.md`「Windows 混合 DPI 框选（#24）」表格走查并记录（构建版本、分辨率、缩放、排列、结果、截图）：单屏 100%/150%、主屏 100% + 副屏 150%（左/上，负坐标）、双屏 125%/200% 双向跨屏、Esc/右键/托盘隐藏取消；通过条件：边框跟随指针、压暗只覆盖选区外、标签数值按锚点屏换算、只识别框内文字、取消后恢复窗口且无残留选框。
  - [ ] 资源与性能：连续拖动 5 秒内 `WM_PAINT` 高频触发下 GDI 句柄数稳定（任务管理器/Process Explorer 观察或代码审查：pen/brush/font 只在初始化/DPI 变化时创建，销毁时释放）。
  - [ ] 托盘：Windows 实机在 100%/125%/150%/200% 缩放下图标清晰不糊、菜单标题与快捷键项正确、显示/隐藏互斥项随窗口状态切换、tooltip 带状态词、双击触发截图、退出正常；`tools/smoke/desktop-smoke.ps1` 框选与 Esc 步骤仍通过（如新增提示条导致等待条件变化，同步更新脚本）。
- **独立性 / 依赖**：不依赖 T1–T7（颜色值在此 crate 内以具名常量声明，可选共享 `theme` 令牌但非编译依赖）；`shell.rs` 的 `set_status` 由 T4 状态机调用，T4 合入前可先接固定字符串。**必须 Windows 实机验证的部分不得仅以 `cargo check` 代替**。

---

## T9 · UI 回归测试基建与用例补充

- **优先级 / 复杂度**：P1 · M（1.5–2 人日）
- **类型**：测试补充
- **目标模块 / 文件范围**
  - 新增 `apps/desktop/src/test_support.rs`（`#[cfg(test)]` 公共模块：`harness_for`、`stub_engine`、`text_result`、`result_with_text`、`drop_file`、`pump_until`、`copied_text`、`click_and_collect_copy`、`await_*`，来自 `main.rs:582-705`、`1205-1227`）
  - `apps/desktop/src/main.rs:560-1455` 测试段拆分为 `main.rs` 的 `mod tests` 调用公共 helper，并新增交叉功能用例（或 `src/tests/*.rs` 子模块）
  - `apps/desktop/Cargo.toml`（可选 dev-dependencies 评估）、`.github/workflows/ci.yml`（如调整测试步骤）
- **当前问题 / 迁移背景**
  - 桌面端 48 个测试全部内联在 `main.rs:560-1455` 及各模块尾部，大量直接访问 `Desktop` 私有字段（`from_engine`，main.rs:153-167），UI 重构（T1–T8）会反复改动同一批断言字符串；helper 无法在其他测试模块复用。
  - 缺失覆盖：主题令牌与浅色默认、StatusPill/AlertBanner/Toast 组件状态、Toast 1.8s 消失、设置/导入模态互斥、历史抽屉载入与清空回执、三档断点布局、取消识别后文本保留、纯图标按钮的无障碍名称、拖拽悬停高亮。
  - `egui_kittest 0.38.1` 只启用了 `eframe` feature（`apps/desktop/Cargo.toml:24`），未启用 `snapshot`（其 `wgpu` 依赖会引入 wgpu 30 栈，与当前 eframe 的 glow 后端并存，构建体积与 CI 时间成本需评估）；HANDOFF 明确 headless 测试是逻辑与 kittest 驱动真实 `eframe::App`（`main.rs:582-586`）。
- **预期改动**
  1. 抽取 `test_support.rs`，现有 48 个用例逐个迁移调用方，**不改变任何断言强度**；保持 `Harness::builder().allow_missing_glyphs().build_eframe(move |_| app)` 的构造方式。
  2. 新增用例（建议一个功能一个 `#[test]`，名称直述行为）：
     - `theme_defaults_to_light_and_exposes_tokens`（T1 合入后）
     - `layout_breakpoints_show_expected_actions`（720 / 600 / 420 三档，T3）
     - `hovering_a_file_highlights_the_window_and_drop_still_runs_ocr`（T3）
     - `settings_and_import_are_mutually_exclusive_and_esc_closes`（T7）
     - `toast_receipt_appears_for_copy_and_expires_after_1800ms`（T2/T4；用注入时间或纯函数，不真实 sleep）
     - `history_drawer_loads_entry_into_editor_and_clears_with_toast`（T6）
     - `cancelling_recognition_keeps_text_and_returns_to_ready`（T5/T4）
     - `icon_only_buttons_have_accessible_names`（遍历所有按钮，断言非「」标签）
     - `legacy_utf16_config_is_accepted`（T7）
  3. 可选快照：评估启用 `egui_kittest` 的 `snapshot` feature；若启用，仅在本地/单一约定环境生成 3 张基线（720 空态、720 识别完成、420 窄态）并明确 CI 不默认跑像素 diff 的原因；若评估后不采用，在 `benchmarks/` 或 `README` 记一条决策说明（避免 uv/wgpu 体积不可控）。
  4. CI：`.github/workflows/ci.yml` 中现有 `cargo test --workspace --locked` 已覆盖；补充失败可定位输出（如显式跑 `cargo test -p tianruo-desktop --locked -- --test-threads=1` 若并行影响计时断言），不引入新 runner。
- **验收标准**
  - [ ] 抽取后 `cargo test -p tianruo-desktop --locked` 用例数不少于迁移前（48）且全部通过；`main.rs` 测试段与 `test_support.rs` 无重复 helper 定义；diff 中不出现被删除的断言。
  - [ ] 新增用例 ≥ 8 个，且每个都在 PR 说明中做过一次**反向验证**（临时改坏对应实现确认该用例失败，再恢复），保证测试有效而非恒绿。
  - [ ] Toast 相关用例不依赖真实 1.8s 等待，单个桌面测试用例均耗时 < 2s（记录运行时间）。
  - [ ] `cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo fmt --all -- --check` 通过。
  - [ ] 测试运行说明（含允许缺字形的限制、Windows-only 用例的 `cfg` 条件）更新到 `README.md` 的 Testing 小节；并顺便把 `docs/ui-design/UI_DESIGN.md` 缺失与 `_shots/` 不入库的提醒列入 PR 检查项（或单独补文档）。
- **独立性 / 依赖**：它消费 T1–T8 的既有实现与约定，属于收口任务，但**可以先行**抽 helper（不影响其它任务）；建议最后合入新增用例。

---

## T10 · 依赖迁移：ort 离线收敛与 ONNX Runtime 1.32 升级

- **优先级 / 复杂度**：P1 · M（1–2 人日；若执行到 1.32 真模型回归按 L 计）
- **类型**：依赖迁移、可复现构建
- **目标模块 / 文件范围**
  - `crates/onnx/Cargo.toml`（`ort = "=2.0.0-rc.15"` 的 feature 组合：Windows 为 `default-features = false, features = ["load-dynamic", "api-31"]`，非 Windows 却使用默认 feature）
  - `Cargo.lock`
  - `tools/ci/setup-onnxruntime.ps1`、`tools/package-runtime.ps1`（固定 1.31.0 与 SHA-256）、`.github/workflows/ci.yml`、`README.md`、`HANDOFF.md`（#47 段落）
- **当前问题 / 迁移背景**
  - `HANDOFF.md:146-150`（#47）：ort 最新为工作区锁定的 `2.0.0-rc.15`；上游 ONNX Runtime 已发布 `1.32.0`（Linux Python 基准在用它），而 Windows Rust 绑定通过 `api-31` 动态加载并固定打包 `1.31.0`。任何升级都必须在同机、同模型、同输入下记录实际加载版本并比较 p50/p95 与 RSS，且过 Linux 工作区测试、Windows MSVC 检查、release 构建、tiny/small/medium 官方回归与方向模型集成测试；更换 DLL 需同步来源、版本和 SHA-256。
  - 结构性风险：非 Windows 目标使用 ort 默认 feature（会触发构建期下载 ONNX Runtime，`Cargo.lock` 中的 `ureq`、`hmac-sha256`、`lzma-rust2` 等即由此进入），离线/内网构建不可复现，且与 Windows "动态加载外部 DLL" 的路径不一致；`crates/onnx/src/lib.rs` 的运行时缺失文案写死为 1.31+。
- **预期改动（两步，明确可独立交付）**
  1. **离线收敛（必做）**：非 Windows 的 ort 依赖改为显式 feature 集、关闭隐式下载（使用本机预置的 ONNX Runtime 动态库或 `ORT_LIB_LOCATION` 等官方机制，以锁定 rc.15 的文档为准）；`cargo tree -p tianruo-onnx -e features` 不再出现构建期下载类依赖；Linux CI 增加安装/指向 1.32.0 动态库的步骤与文档说明；`crates/onnx/src/lib.rs` 的版本提示文案与常量统一，不再写死单一版本。
  2. **Windows 1.32 升级（先验证可行性）**：确认 ort rc.15 是否提供 `api-32` feature（或 crates.io 是否已有支持 1.32 的绑定版本）。
     - 若提供：Windows 依赖切到 `api-32`；把 `setup-onnxruntime.ps1` 与 `package-runtime.ps1` 的版本与 SHA-256 更新为 1.32.0 官方发布值（先从官方发布页核对哈希再写脚本）；README/HANDOFF 更新版本与回归记录。
     - 若未提供：不强行升级，保持 `api-31` + 1.31.0，并把「ort 未发布 api-32」的结论、复查条件写入 `HANDOFF.md` #47；本任务交付第 1 步与决策记录即视为完成。
  3. 不顺手升级 `image`、`eframe`、`tray-icon`、`windows` 等其它依赖（避免不可控回归）；如确需联动，另开任务。
- **验收标准**
  - [ ] 非 Windows 目标：`cargo tree -p tianruo-onnx -e features` 中不再含 `ureq`/下载下载器类依赖；`cargo build -p tianruo-onnx --locked --offline`（依赖已预取到本机 cargo 缓存后）通过；`cargo test --workspace --locked` 全绿（含 `crates/onnx` 的 5 个测试）。
  - [ ] Windows：`cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked` 通过；`cargo build --workspace --release --locked` 通过；`.github/workflows` 中 ORT 安装与打包脚本版本号、哈希互相一致（脚本内只有一处版本真源或两处同步并有说明）。
  - [ ] 若升级到 1.32：`ORT_DYLIB_PATH` 指向 1.32.0 `onnxruntime.dll` 时 probe 示例与桌面端可加载成功；有模型的机器上 `cargo test -p tianruo-paddle-ocr --test official --locked -- --ignored` 与 `cargo test -p tianruo-desktop recognize_dropped_fixture --locked -- --ignored` 通过；small 模型 benchmark 前后 p50/p95/RSS 记录在 `benchmarks/` 或 PR 说明中，p50 无超过 5% 的系统性退化（退化超过阈值则回退版本并记录数据）。
  - [ ] `runtime.json`（`tools/package-runtime.ps1` 生成）中版本字段与打包 DLL 实际版本一致；更换 DLL 时来源与 SHA-256 有记录。
  - [ ] `HANDOFF.md` #47 段落与 `README.md` 的 ORT 版本说明同步更新（含"未提供 api-32 时的决策"或"已升级 1.32"两种结论之一）。
- **独立性 / 依赖**：只动 `crates/onnx/Cargo.toml`、`Cargo.lock`、打包/CI 脚本与版本相关常量；T5 也会改 `crates/onnx/src/lib.rs`（terminate 能力，约 172-211 行），二者仅在该文件的「错误文案/版本常量」小段相邻，建议 T5 先合入。不依赖 T1–T4、T6–T9。

---

## 范围外提醒（不算入 10 项，但不做会留坑）

- `docs/ui-design/UI_DESIGN.md` 被 `preview.html` 页脚引用但文件不存在；`docs/` 整体仍处于未跟踪状态，`_shots/` 约 2.7 MB 设计切片截图不应提交。建议随 T1 或 T9 的 PR 一并处理：补/恢复规范文档、`git add docs/ui-design/preview.html` 与规范文档，忽略 `_shots/`。
- 历史窗口现状 380px、设计为 288px 抽屉；主窗口 620×420 → 720×520，单测里所有依赖旧尺寸的断言需随 T3/T6 更新。
- 现有测试通过文案字符串定位控件（`main.rs:560-1455`），任何文案改动（如「合并复制」与「合并断行」在方案里的重新分组、状态胶囊文本）都必须同步更新测试，并在 PR 描述中列出。
