# T04B · 反馈区渲染、生命周期接线与 Toast 回执

| 字段 | 值 |
|---|---|
| 子任务 ID | T04B |
| 波次 / 可并行对象 | W4，可与 T06B 并行（合并顺序 T04B → T06B） |
| 分支 / worktree | `feat/t04b-feedback`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P0 · L（2–3 人日） |
| 前置依赖 | G3：T01、T02（widgets）、T03A（`reveal_in_explorer`）、T03B（新主窗口与状态槽位/反馈占位）、T04A（`state.rs`）、T05（取消/进度 API）、T06A（`OcrMetrics`）均已合入 |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T4；规范 `UI_DESIGN.md` §5.1 状态矩阵、§5.2 流程、§5.4 文案、§7.3；契约 `CONTRACTS.md` §1/§2.2/§2.4/§2.5/§2.7/§2.8/§3 |

## 1. 角色与目标

你是本仓库的 Rust 桌面工程师，只负责 **T04B：实现反馈区（状态胶囊、进度条、AlertBanner、取消按钮）并把 OCR 生命周期、错误分类、重试/热重载、取消与复制 Toast 接入 `main.rs`**。
交付后：模型缺失/识别失败/空结果/识别中/加载中各有明确形态且可操作；取消识别可用并保留旧文本；重试加载与热重载（失败→重试，就绪后修改设置仍按"重启生效"提示除非手动重试）符合设计；复制/保存等回执走统一 Toast；`main.rs` 不再保留 `error: Option<String>` 这套混装错误。

**非目标**：不重写 `state.rs` 规则（T04A 提供，只调用；不足走 `CONTRACT_CHANGE_REQUEST`）；不重排主窗口布局/操作栏/编辑栏（T03B 已做，你只接反馈槽位与状态显示）；不做历史抽屉/历史模型（T06B；你只把写历史收敛为 `record_history`）；不做设置/导入模态（T07B）；不改 `theme.rs`/`widgets/**`/`core`/`paddle-ocr`/`onnx`。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md`（§2.4、§2.5、§2.7、§2.8、§3 重点）、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_DESIGN.md` §5.1–§5.4、§7.3、§7.4；`preview.html` D/E 段与 Toast/Alert 组件段。
3. 代码（以 G3 合入后的最新源码为准）：
   - `apps/desktop/src/state.rs`（`EnginePhase`/`EngineFailure`/`FeedbackModel`/各 `AlertAction` 等，全部实际 API）
   - `apps/desktop/src/widgets/{pill,banner,toast,button}.*`、`theme.rs`
   - `apps/desktop/src/panels/header.rs`（`status_slot` 接线点注释）、`panels/action_bar.rs`、`panels/editor_card.rs`、`panels/feedback.rs`（G0 空占位）
   - `apps/desktop/src/main.rs:44-360`（`Engine`、`check_model_files`、`EngineState`、`load_engine`/`poll_engine`/`engine_failed`、`begin_request`/`drop_image`/`decode_image`/`poll_image`/`submit_image`/`receive`/`trim_history`）、`main.rs:441-478`（`logic`）、`main.rs:480-557`（新 `ui()` 由 T03B 重写，找 `status_slot`/反馈占位）
   - `crates/core/src/lib.rs`（T05 的 `OcrEvent`/`OcrControl`/`OcrError::Cancelled`、`OcrWorker::cancel`、`OcrResult.metrics`）、`crates/paddle-ocr`（进度/取消语义，只读）
   - `crates/windows-platform/src/dialog.rs`（`reveal_in_explorer`）
4. 测试资料：`main.rs:560-1455`（重点：`model_load_failure_shows_error_and_disables_actions`、`loaded_model_ui_reports_size_and_enables_capture_only`、`dropped_png_runs_ocr_updates_editor_and_copies_text`、`dropped_unsupported_file_shows_read_error_and_keeps_text`、`backend_failure_is_shown_and_keeps_existing_text`、`empty_ocr_result_reports_no_text`、`editing_text_clears_pending_and_late_result_is_ignored`、`rapid_drops_keep_only_the_latest_result`、`stale_results_and_errors_preserve_edits`、`history_keeps_twenty_successful_snapshots_and_ignores_invalid_results`、`auto_copy_is_opt_in_once_per_result_and_does_not_modify_the_editor`、`blocked_load_allows_edit_and_repaint_then_retries_with_new_settings`）；`stub_engine`/`result_with_text`/`pump_until` helper；`harness_for`。

## 3. 职责边界

**必须做**
- 实现 `apps/desktop/src/panels/feedback.rs`：按 `FeedbackModel` 用 `widgets` 渲染 `status_pill` + 进度条（`progress_percent` 为 `Some` 时显示 2px 线性进度；`None` 且 `busy` 时可用不定态/仅胶囊，按设计稿） + 多个 `AlertBanner`（含标题/说明/等宽路径滚动区/操作按钮/关闭） + 取消识别按钮；返回 `Option<FeedbackAction>`（`RetryLoad`、`RevealModelDir`、`RetryRequest`、`CancelRecognition`、`DismissAlert(usize)` 或等价）。
- `main.rs` 生命周期重构：
  - 用 `state::EnginePhase`/`EngineFailure` 替代 `EngineState::{Loading,Ready,Failed}` 与 `error: Option<String>`；`check_model_files` 返回缺失路径列表（可委托 `state.rs` 的分拣函数），`Engine::load` 错误分类为 `ModelMissing`/`Runtime`/`LoadFailed`。
  - `load_engine` → `reload_engine`：允许从 `Failed` 与 `Ready` 发起；`Reloading` 期间保留旧文本；加载线程完成后替换 `Engine` 并安全关闭旧 worker（`shutdown()` 放后台线程或立即 join 会阻塞 UI——优先在加载线程完成后对旧 worker 调 `shutdown` 后 drop，或先 drop 旧 worker（非阻塞 detach）再建新；在注释说明选择并确保任一时刻最多一个 `tianruo-ocr` 线程在跑推理；简单实现：新引擎就绪后 `std::mem::replace` 旧 worker 并 `shutdown` 其结果忽略/记录）；加载期间 `queued_drop` 只保留最后一条的既有语义保持。
  - `receive`/`logic`：处理 `OcrUpdate`/进度事件（T05 API 实际形态）→ 更新 `FeedbackModel.progress_percent`；处理完成：成功非空 → 更新 text、写历史（通过 `record_history`）、自动复制；空结果 → 状态转空结果（保留旧文本、不写历史、不显示红色失败）；取消 → 回就绪、保留旧文本、不写历史、不弹错误；失败 → 失败 Alert（保留旧文本）；旧 generation 一律丢弃（既有语义不得回退）。
  - `cancel_ocr`：接到 `feedback.rs` 的 `CancelRecognition` 动作：调用既有 T05 `worker.cancel(gen)`/清 `pending`，立即回到就绪视觉态（不等 worker 返回；迟到 `Cancelled` 结果丢弃）。
  - 「重试」动作（`RetryRequest`）：按设计稿「可重试或更换图片」——若最近一次请求有缓存的 `ImageInput` 则重新提交（generation 递增）；否则该操作不显示/禁用。若保留 `ImageInput` 成本高（占内存），可只对当前 `pending` 失败缓存一次并在成功后释放；至少对 `RetryLoad` 必须可用。实现选择写入报告。
  - `RevealModelDir`：调用 `tianruo_windows_platform::reveal_in_explorer(&model_root)`（模型根目录可从 `settings.model()` 或 failure.root 取得；失败用错误 Alert 文本展示，不 panic）。
  - `copy_with_toast(&mut self, ctx, text)`（契约 §2.8）：发剪贴板并 `toast.show(Success, format!("已复制 {} 个字符", text.chars().count()))`；把工具栏「复制全部 / 合并复制 / 自动复制」接入（`git grep copy_text` 收口；若 T03B 的 `action_bar` 已直接 `copy_text`，在本任务内改成调用该 helper 并相应更新 `panels/action_bar.rs` 吗？——**不允许改 `action_bar.rs`（T03B 所有）**；本任务在 `main.rs` 暴露 helper 并在合并后由主代理替换 `action_bar.rs` 中的调用；你在报告中写明需要替换的调用位置。若能在不改 `action_bar.rs` 的前提下让复制动作经过 `Desktop` 方法，请优先采用。）
  - `Toast` 状态放入 `Desktop`（`toast: ToastState`）；在 `logic()` 中按剩余时间 `request_repaint_after`，在 `ui()` 末尾（或 `windows()` 之后）调用 `toast.paint(ui.ctx())` 一次（通过 `panels` 层或 `main.rs` 的既有入口；若 `ui()` 由 T03B 所有，可将 toast 绘制放在 `self.windows(ui.ctx())` 调用之后/内部——T03B 已保留该调用，允许你在 `windows()` 末尾绘制 toast）。
  - 状态胶囊/警告接线：模型加载中、就绪、识别中（带耗时/进度/取消）、模型未加载、截图不可用（DPI 警告）、热键冲突 warning、读图失败、截图失败均进入 `FeedbackModel`；保留 `CONTRACTS.md` §3 的兼容文案（`当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用`、`初始化失败：…` 的根因需可被 `get_by_label_contains` 命中或更新对应用例；优先保留原片段在 Alert 标题/正文中）。
  - `Shell::set_status`（若 T08 提供且在 Windows 编译可用）：在阶段变化处调用（`#[cfg(windows)]`），非 Windows 无操作。
  - `record_history(text: &str)`：将原 `self.history.push_back(text.to_string())` 收敛为单函数并注释 `INTEGRATION(T06B): 升级为 Arc<str> + metrics`；T06B 合并时修改签名，本任务不要把历史条目类型改掉。
- 同步更新受影响测试断言（空结果不再是红色错误、重试入口、错误标题等），并为新状态补测试。

**不得做**
- 不改 `state.rs`/`widgets/**`/`theme.rs`/`core`/`paddle-ocr`/`onnx`/`panels/{header,action_bar,editor_card}.rs`（T03B 所有；需替换调用点时只写报告，由主代理处理）；不改 `panels/history_drawer.rs`/`history.rs`（T06B）；不改设置/导入模态（T07B）。
- 不改 `OcrWorker` latest-only/generation 语义；不删除既有行为断言（空结果/过期结果/编辑清 pending 等）。
- 不新增依赖；不提交临时截图。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `apps/desktop/src/panels/feedback.rs` |
| 允许写入（最小接线） | `apps/desktop/src/main.rs`：`Engine`/`EngineState`/`check_model_files`/`load_engine`/`poll_engine`/`engine_failed`/`begin_request`/`drop_image`/`decode_image`/`poll_image`/`submit_image`/`receive`/`trim_history`（44–360）、`Desktop` 字段（98–131）、`logic()`（441–478）、`windows()` 末尾 toast 绘制（与 T07B 共处一函数，合并顺序 T04B 先于 T06B 但与 T07B 已在 G3 合入，按最新代码改）、反馈槽位接线（T03B 新增的 `status_slot`/反馈占位调用处）；测试段 |
| 允许写入（清理） | 旧 `ui()` 中反馈/警告渲染若已由 T03B 迁到面板，按 T03B 注释的 `INTEGRATION(T04B)` 位置替换 |
| 只读 | `state.rs`、`widgets/**`、`panels/{header,action_bar,editor_card}.rs`、`history.rs`/`history_drawer.rs`、`settings.rs`/`legacy_config.rs` |
| 禁止触碰 | `docs/`、`Cargo.toml`/`Cargo.lock`、其它任务拥有的文件 |

## 5. 实现要求

1. 单一事实来源：`Desktop` 持有 `engine`（`EnginePhase` 或 `Option<Engine>` + phase）、`pending`、`text`、`last_outcome`、`alerts`/`warnings` 来源（热键 warnings、DPI 状态、最近失败）、`toast`、`progress`；`FeedbackModel` 由这些经 T04A 纯函数派生（不要在两处各拼一套状态）。
2. 空结果/失败/取消/成功四分类必须来自 `state.rs` 的判定函数（可对 `OcrCompletion` 映射）；取消不产生错误颜色、不写历史、`pending=None`；`stale` generation 结果不改变任何可见状态。
3. 错误路径 `unwrap()` 禁止；`reveal_in_explorer`/后台加载失败均转为可见反馈而不是 panic。
4. 取消按钮在 `busy && can_cancel` 时可点；点击后状态立即回就绪（按钮消失/禁用），文本保留；若此时用户立即拖入新图片，新 generation 正常处理。
5. Toast 1.8s 自动消失（`ToastState` 负责），`logic()` 请求重绘；`toast.paint` 每帧调用一次（不要重复绘制）。
6. 热重载：`重试加载模型` 在 `Failed` 与 `Ready` 都应可用（设计稿 E 态在 failed；`Ready` 下修改设置后通过重启提示说明，但允许手动重试按钮存在）；`Reloading` 期间禁用重复触发；加载完成/失败更新 phase；失败保留旧文本。
7. 文案兼容：`UI_DESIGN.md` §7.4 表 + `CONTRACTS.md` §3 全部保持可查或在本任务同步更新用例并列出映射。

## 6. 测试要求与测试资料

在 `main.rs` 测试段（沿用 `harness_for`/`stub_engine`/`pump_until`/`result_with_text`）新增/更新：
- `model_load_failure_lists_missing_files_and_retries`：缺失文件列表含 `inference.onnx` 等路径；有「重试加载模型」「检查模型目录」按钮；点击重试后进入 Loading 且 stub 加载计数增加；失败后旧文本/编辑区仍可用。
- `empty_result_is_not_an_error_and_keeps_text`：空结果不出现「识别失败」/无红色 danger 语义（可断言出现「未识别到文字」、不出现「识别失败」、`text` 保留、历史不新增）。
- `backend_failure_shows_retryable_banner_and_keeps_text`：失败横幅标题/详情可查（`查看详情` 展开后含错误串），文本保留。
- `cancelling_recognition_keeps_text_and_returns_to_ready`：用阻塞/可取消 stub backend（按 T05 的 `OcrControl` 实现）提交任务 → 点击「取消识别」→ 状态回就绪、旧文本保留、不写历史；迟到 `Cancelled` 结果被忽略；随后新请求正常完成。
- `copy_actions_show_toast_receipt`：点击「复制全部」后剪贴板命令与「已复制 N 个字符」toast 出现；`合并复制` 同理；自动复制路径也应产生 toast（按设计稿「复制成功」）。
- `reload_keeps_old_text_until_new_engine_ready`（若可行）：通过可控 stub 加载验证 `Reloading` 状态文本/胶囊。
- 更新既有用例：`model_load_failure_shows_error_and_disables_actions`、`backend_failure_is_shown_and_keeps_existing_text`、`empty_ocr_result_reports_no_text`、`auto_copy_is_opt_in_once_per_result_and_does_not_modify_the_editor`、`blocked_load_allows_edit_and_repaint_then_retries_with_new_settings` 等（保留原行为验证意图，允许文案/节点名变化）。
- 面板内测试：`feedback::area` 可用 `Harness` 单独渲染或通过主 harness 覆盖；`ToastState` 过期逻辑由 T02 测试，本任务测接线（`logic` 在过期后不再绘制）。
- 命令：

```bash
cargo fmt --all -- --check
cargo test -p tianruo-desktop --locked
cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

- 至少 2 条关键用例反向验证（如取消后文本被清空、错误分类把空结果判成失败、Toast 未发出）。

## 7. 文档要求

- `panels/feedback.rs` 模块注释：状态 → 呈现映射、动作回传、进度条规则、与 `state.rs` 的分工。
- `main.rs` 生命周期注释：engine 重载线程与旧 worker 释放策略、`record_history` 的 `INTEGRATION(T06B)` 标记、toast 绘制唯一位置。
- 需要更新 `HANDOFF.md`「重要接口」中 `OcrWorker`/状态相关一句（如与 T05 段落冲突仅在报告给建议，不强行改）；不新增零散文档。

## 8. 验收标准

- [ ] 反馈区由 `panels/feedback.rs` 按 `FeedbackModel` 渲染：胶囊 5 态、进度条、Alert（标题/说明/路径滚动/操作/关闭）、取消按钮。
- [ ] `main.rs` 不再有 `error: Option<String>` 与旧 `EngineState`；模型缺失列出缺失文件；空结果/失败/取消/成功正确分流且保留旧文本语义。
- [ ] 取消可用：立即回就绪、保留文本、不写历史、迟到结果忽略、新请求正常。
- [ ] 重试加载与热重载（至少 Failed→Loading→Ready）可用；`RevealModelDir` 调平台函数并容错。
- [ ] 复制全部/合并复制/自动复制产生「已复制 N 个字符」toast（若 `panels/action_bar.rs` 的调用点由主代理替换，需在报告中精确列出位置）。
- [ ] 既有 48+ 桌面用例语义保留并通过；`cargo fmt --all -- --check`、`cargo test -p tianruo-desktop --locked`、`cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 全绿。
- [ ] 至少 2 条关键用例反向验证；diff 未越过 §4；按七项格式汇报。

## 9. 输出与汇报格式

七项格式；「变更摘要」给出：生命周期状态表（旧 → 新）、`FeedbackModel` 派生入参、`record_history` 签名（给 T06B 集成）、`copy_with_toast` 定义及仍需主代理替换的 `action_bar.rs` 调用位置、`INTEGRATION(T06B)` 标记位置；「未完成/风险」注明真实模型下的取消时序与 Windows 实机未验收项。
