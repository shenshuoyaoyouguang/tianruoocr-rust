# T03B · 主窗口四段布局、响应式断点与编辑区升级

| 字段 | 值 |
|---|---|
| 子任务 ID | T03B |
| 波次 / 可并行对象 | W3，可与 T07B 并行 |
| 分支 / worktree | `feat/t03b-main-window`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P0 · L（2.5–3.5 人日） |
| 前置依赖 | G2：T01（theme）、T02（widgets，读其最终 API）、T03A（`pick_image_file`/`FILE_DIALOG_SUPPORTED`）、T04A（`state.rs` 状态枚举）、T06A（`OcrMetrics`）均已合入 |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T3；规范 `UI_DESIGN.md` §2.2–§2.3、§5.2、§6、§7.3、§7.4；契约 `CONTRACTS.md` §1/§2.2/§2.3/§3 |

## 1. 角色与目标

你是本仓库的 egui 界面工程师，只负责 **T03B：重构主窗口为四段结构（头部栏 → 操作栏 → 反馈区占位 → 编辑卡片），实现 720/560 断点、空状态、「选择图片…」入口、拖拽悬停高亮、查找替换栏计数/未找到态**。
交付后：`main.rs` 的 `ui()` 只剩面板调用；720/600/420 三档宽度下布局行为可被 kittest 断言；默认浅色样式下视觉层级符合设计稿（大方向由组件与令牌保证）。

**非目标**：不实现反馈区内部（状态胶囊/Alert/Toast/进度/取消，由 T04B 在 W4 接线；本任务先保留最小占位/旧逻辑兼容）；不做历史抽屉（T06B）与设置/导入模态（T07B，本任务保留 `self.windows(ui.ctx())` 调用不删）；不改进程逻辑（`receive`/`load_engine`/`cancel_ocr` 不改，除新增 `pick_image` 调用入口）；不改 `theme.rs`/`widgets/**`/`state.rs` 的公共契约（缺什么写 `CONTRACT_CHANGE_REQUEST`，必要时在本地按现有 API 组合实现并在报告标注）。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md`（尤其 §1、§2.2、§2.3、§3）、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_DESIGN.md` §2.2（层级）、§2.3（主窗口四段布局规格）、§3（令牌）、§5.2（关键流程）、§6（响应式与窗口适配：断点 720/560、最小 420×360）、§7.3（自绘/控件要点）、§7.4（文案兼容表）；`preview.html` A–E 主窗口段。
3. 代码（以 G2 合入后的最新源码为准）：
   - `apps/desktop/src/main.rs:441-478`（`logic`：`hovered_files`/`dropped_files`、截图/图片提交、worker 轮询）、`main.rs:480-557`（`ui()` 现状）、`main.rs:240-313`（`begin_request`/`drop_image`/`decode_image`/`submit_image`）、`main.rs:355-437`（`windows()`，保留调用）、`main.rs:98-131`（`Desktop` 字段）
   - `apps/desktop/src/theme.rs`、`apps/desktop/src/widgets/**`、`apps/desktop/src/state.rs`（实际公开 API）
   - `apps/desktop/src/editor.rs`（现有查找/替换/选区逻辑，默认 `ocr_text` id、`reset_editor`）
   - `crates/windows-platform/src/dialog.rs`（`pick_image_file`、`FILE_DIALOG_SUPPORTED`）
4. 测试资料：`apps/desktop/src/main.rs:560-1455` 全部桌面用例（尤其 `loaded_model_ui_reports_size_and_enables_capture_only` 742、`dropped_png_runs_ocr_updates_editor_and_copies_text` 762、`merged_copy_matches_editor_without_changing_the_original` 813、`settings_and_import_paths_are_named_and_actions_scroll_into_view` 1096、`settings_and_legacy_windows_show_only_their_own_status` 1133、`capture_button_label` 572、`harness_for` 581、`drop_file` 655）；`editor.rs` 3 个单测。

## 3. 职责边界

**必须做**
- 新建/填写 `panels/header.rs`、`panels/action_bar.rs`、`panels/editor_card.rs`（`panels/mod.rs` 已在 W0 声明，若需新增子模块请仅改这三个文件与 `panels/mod.rs` 的再导出，且不删除已有 `pub mod` 行）。
- 重写 `main.rs` 的 `ui()` 为四段布局，并保留对 `self.windows(ui.ctx())` 的调用。
- 断点纯函数（放 `action_bar.rs` 或 `panels/mod.rs`，名称自定、rustdoc 完整）：`width >= 720` 宽 / `560 <= width < 720` 中 / `< 560` 窄；单测锁定 559.9/560/719.9/720。
- 操作栏分层：
  - 主 CTA「截图识别」（可查询文本固定 `截图识别`；`lg` 尺寸；快捷键以独立 `kbd` 兄弟元素显示，不拼进按钮名；非 Windows 文案 `截图识别（仅 Windows）` 兼容现有测试），`can_capture()` 与旧 `start_capture` 流程不变。
  - 结果操作组：`复制全部`、`合并复制`、`合并断行`、`查找替换`（保留现有可查询文案；窄断点下收进「更多」菜单，AccessKit 名如「更多操作」或按设计稿 `⋯`，菜单项保留原可查询文案以便测试；`合并复制` 语义不变）。
  - 面板开关：历史、设置（图标按钮 + Tooltip + AccessKit 名「历史」「设置」），仍切换 `show_history`/`show_settings` 布尔（T06B/T07B 会替换为抽屉/模态）；「导入旧版参数」不再作为根级按钮常驻（设计稿要求收进设置的高级区）。**过渡决策**：本任务把 `导入旧版参数` 放进「更多」菜单的末尾（保留可查询文案 `导入旧版参数`，点击后仍切换 `show_legacy_import` 并滚动到旧窗口的导入控件，保证现有导入相关用例在 T07B 合入前保持通过）；T07B 合入后把它移到设置模态「高级」区并更新对应用例。请在报告中把该过渡方案标为 `INTEGRATION(T07B)`。
  - 空状态（文本为空且无识别中/读图中）：图标 + 标题「拖入图片，或框选屏幕文字」+ 一句说明（含 `Ctrl+Shift+F4` 键帽）+ 主「截图识别」+ 次「选择图片…」；窄断点纵向堆叠、说明最多两行。
  - 「选择图片…」：点击调用 `tianruo_windows_platform::pick_image_file(None)`；`Ok(Some(path))` → `self.drop_image(&path)`（复用既有解码/generation 逻辑）；`Ok(None)` 静默；`Err(e)` 显示既有错误通道（如 `self.error = Some(...)`，T04B 会接管）；`!FILE_DIALOG_SUPPORTED` 时按钮禁用（或隐藏）并可查 `accesskit_node().is_disabled()`。
  - 拖拽悬停：`logic()` 记录 `hovered = ctx.input(|i| !i.raw.hovered_files.is_empty())` 到 `Desktop` 新字段 `hovering_files: bool`（允许改 `logic()` 中 `dropped_files` 读取附近 3–5 行，保持落点逻辑 `mem::take`/`last()` 语义不变）；`ui()` 在 `hovering_files` 时整窗高亮（用 `Area`/`Order::Foreground` 浅蓝遮罩 + 文本「松开鼠标开始识别」，参考 UI_DESIGN §7.3）。
  - 编辑卡片：`editor_card.rs` 包裹 `self.editor(ui)`；非空时显示标题行「识别结果」与统计（`N 字 · M 行`；如 `OcrMetrics` 可用则 `metrics` 优先，否则由 `text` 派生 `chars/lines`，并在 T06A 已合入的前提下直接使用其语义保持一致）；`editor.rs` 中查找栏升级：常驻或按 `search.open` 展开（保留 `查找替换` 切换语义）：无结果时显示「未找到」并给输入框 warning 描边（同步更新 `editor.rs`/`main.rs` 中「未找到匹配项」断言）；有结果时显示等宽 `n / total` 计数；命中高亮使用 `Match`/`MatchCurrent` 令牌或 `theme::MATCH_BG`/`MATCH_CURRENT_BG`（用 `TextEdit::layouter` + `LayoutJob` 背景色实现，仅影响渲染，不改文本/选区/替换逻辑）。若实现渲染高亮的成本超预期，可先实现计数 + 未找到态 + 保持现有选区跳转行为，将背景高亮作为明确未完成项写入报告（不得静默省略）。
  - 保留按钮/控件可查询文案表：见 `CONTRACTS.md` §3。
- 同步更新 `main.rs` 测试模块中因布局/文案变化而失效的查询（仅限布局/文案相关断言；不得删除行为断言）。

**不得做**
- 不修改 `receive`/`load_engine`/`poll_engine`/`worker` 语义；不新增/修改 `OcrWorker` 调用逻辑（除 `hovering_files` 读取）。
- 不实现/不改 `panels/feedback.rs`（空文件或占位由 T04B 填）、`history_drawer.rs`（T06B）、`settings_modal.rs`/`legacy_modal.rs`（T07B）、`settings.rs`/`legacy_config.rs`/`shell.rs`/`theme.rs`/`widgets/**`/`state.rs`。
- 不删除 `windows()` 与三个旧浮动窗（后续任务替换）；不修改 `Desktop` 的 OCR 状态字段（`engine`/`pending`/`text`/`history`/`error` 等），只新增视图状态（如 `hovering_files`）。
- 不新增依赖；不把 Windows 对话框逻辑直接写进 `main.rs`（统一调 `tianruo_windows_platform::*`）。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `apps/desktop/src/panels/header.rs`、`panels/action_bar.rs`、`panels/editor_card.rs`（新建/填充）、`panels/mod.rs`（仅追加再导出，不删已有 `pub mod`）、`apps/desktop/src/editor.rs` |
| 允许写入（最小接线） | `apps/desktop/src/main.rs`：`ui()`（480–557 行重写为四段委托）、`logic()` 中 `hovered_files` 读取附近、`Desktop` 新视图字段、新 helper `pick_image()`（约 240–313 区域，加注释）；测试段中与布局/文案相关的查询同步 |
| 只读 | `theme.rs`、`widgets/**`、`state.rs`、`editor.rs` 逻辑（除外观/查找栏外不改选区算法）、`windows-platform/**`、`settings.rs` |
| 禁止触碰 | `docs/`、`Cargo.toml`/`Cargo.lock`、`panels/feedback.rs`/`history_drawer.rs`/`settings_modal.rs`/`legacy_modal.rs` 内容（保留原样/空文件）、其它任务拥有的文件 |

## 5. 实现要求

1. **四段结构与断点**：`header(ui, ...)`（品牌「天若 OCR」+ 状态区：本任务可用 `state.rs` 的枚举派生简单文本/胶囊，或直接调用 `widgets::status_pill`；W4 T04B 会把状态区换成 `panels::feedback::area`；为避免 W4 大改，请把状态区渲染收敛到 `panels/header.rs` 的一个函数 `status_slot(ui, &Desktop)` 并注释 `T04B 接线点`）；`action_bar` 依据 `breakpoint_for_width(ui.available_width())` 渲染；`feedback_placeholder` 可先显示旧式 warning/error 文本（保持 `当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用`、`shell.warnings`、`self.error` 可被现有测试查询到，T04B 会替换为 AlertBanner）；`editor_card` 包裹 `self.editor(ui)`。
2. 窗口宽度变化在 kittest 中由 `harness.set_size(Vec2::new(w,h))` 驱动；断点判断必须用 `ui.available_width()`，不得读取屏幕尺寸或 `pixels_per_point`。
3. 颜色/圆角/间距/字号全部来自 `theme::*`；按钮/胶囊/键帽用 `widgets` API；无 `Color32::from_rgb` 字面量。
4. 拖拽悬停高亮使用 `Order::Foreground` 的 `Area`，不拦截鼠标事件（不要加交互 sense）；不改变 `dropped_files` 处理。
5. 选择图片按钮在非 Windows/对话框不可用时禁用且不 panic；Windows 下在 kittest 中不真正弹窗（测试只断言按钮存在/启用与错误分支处理可用纯函数或注入闭包；不能为了测试引入生产开关，可把按钮动作抽为 `fn on_pick_image(&mut self, result: Result<Option<PathBuf>, OcrError>)` 纯逻辑并在测试直接调用）。
6. 查找栏文案：无结果按 `UI_DESIGN.md` §7.4 改为「未找到」，并在本任务内同步更新 `editor.rs` 与 `main.rs` 的相关断言；命中计数显示为 `n / total`（等宽）；高亮实现注意保留现有选区跳转（`next`/`replace` 行为不得改变，现有 3 个 editor 测试通过）。
7. 保持 `Desktop::ui` 的 `Capture::Idle` 守卫语义（截图进行中主窗口不可交互/直接返回，`main.rs:482-484`）。

## 6. 测试要求与测试资料

- 复用 `main.rs` 测试段 helper（`harness_for`、`stub_engine`、`drop_file`、`pump_until`、`copied_text`、`click_and_collect_copy`、`await_engine` 等）；新增/调整用例建议：
  - `layout_breakpoints_show_expected_actions`：`720×520` 下 `复制全部`/`合并断行`/`查找替换` 与主 CTA 在根级可查；`600×480` 下主 CTA 与「更多操作」可查、被收纳项不可在根级直接查到（或点击「更多操作」后菜单项可查）；`420×360` 下空状态两个操作按钮（`截图识别`、`选择图片…`）可查且纵向排列（比较 `rect()` y 坐标）。
  - `empty_state_actions_and_pick_image_flow`：空状态下两按钮存在；调用 `on_pick_image(Ok(Some(png_path)))` 后走完解码/OCR（用 stub engine）并更新文本；`on_pick_image(Ok(None))` 无变化；`on_pick_image(Err(..))` 显示错误且保留旧文本；非 Windows 下按钮 `is_disabled()`。
  - `hovering_files_highlights_window_without_dropping`：设置 `hovered_files` 后 `hovering_files` 为真并出现提示文案「松开鼠标开始识别」，清空后恢复；随后 `dropped_files` 仍只触发一次 OCR。
  - `find_bar_shows_count_and_not_found_state`：输入命中项出现 `1 / 2` 等计数；无结果出现「未找到」且不丢焦点。
  - 更新既有用例查询字符串（如「未找到匹配项」→「未找到」、工具栏入口变化）；**不得删除行为断言**；若因过渡布局导致旧用例（如滚动测试）需要调整，保留其原验证目标并说明。
- 命令：

```bash
cargo fmt --all -- --check
cargo test -p tianruo-desktop --locked
cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

- 至少 2 条关键用例（断点、悬停或查找计数）做反向验证并写进报告。

## 7. 文档要求

- `panels/header.rs`/`action_bar.rs`/`editor_card.rs` 模块/函数注释：断点行为、与 T04B/T06B/T07B 的接线点（用 `// INTEGRATION(T04B): ...` 注释标明）。
- `editor.rs` 查找栏渲染说明与令牌使用。
- 不修改 README/HANDOFF；不新增零散文档。

## 8. 验收标准

- [ ] 四段布局落地：`main.rs::ui()` 委托到 `panels::{header, action_bar, editor_card}` 并保留 `self.windows(ui.ctx())`。
- [ ] 断点纯函数与三档 kittest 用例通过；窄窗 420×360 无水平溢出/折行错位（至少按钮可见且可点）。
- [ ] 空状态、选择图片入口（含错误/取消路径）、拖拽悬停高亮、查找计数/未找到态均已实现并有测试；查找高亮若未完成需在报告中列为未完成项并说明原因。
- [ ] 现有 48+ 桌面用例在同步文案后全部通过，且无被删除/放宽的行为断言；`editor.rs` 3 个单测通过。
- [ ] 无字面色值；未改 `theme.rs`/`widgets/**`/`state.rs`/`feedback.rs`/`history_drawer.rs`/模态文件。
- [ ] `cargo fmt --all -- --check`、`cargo test -p tianruo-desktop --locked`、`cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 全绿。
- [ ] 至少 2 条关键用例反向验证；diff 未越过 §4；按七项格式汇报。

## 9. 输出与汇报格式

七项格式；「变更摘要」必须列出：断点函数与签名、四段面板函数签名、`Desktop` 新增字段、给 T04B/T06B/T07B 的接线点注释位置、被改写的既有测试断言映射表；「未完成/风险」注明视觉实机未验收、查找高亮是否完成、过渡期的「导入旧版参数」入口位置。
