# T06B · 历史记录模型与右侧 288px 抽屉

| 字段 | 值 |
|---|---|
| 子任务 ID | T06B |
| 波次 / 可并行对象 | W4，可与 T04B 并行（合并顺序 T04B → T06B；你的分支基于 G3，合入后按 T04B 的新 `receive`/`record_history` 适配） |
| 分支 / worktree | `feat/t06b-history`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P1 · L（2–3 人日） |
| 前置依赖 | G3：T01、T02、T03A（`local_now`）、T03B（主窗口与抽屉槽位）、T06A（`OcrMetrics`）已合入 |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T6（历史部分）；规范 `UI_DESIGN.md` §2.4、§4、§5、§6、§7.3；契约 `CONTRACTS.md` §1/§2.3/§2.6/§2.7/§2.8/§3 |

## 1. 角色与目标

你是本仓库的 Rust 桌面工程师，只负责 **T06B：把历史从 `VecDeque<String>` 升级为带指标/时间的 `HistoryEntry` 模型，并用右侧 288px 停靠抽屉（窄窗覆盖层）替换旧 380px 浮动窗**。
交付后：历史条目显示两行摘要、相对时间（刚刚 / HH:MM / 昨天 HH:MM / MM-DD）、字数、耗时、复制与「载入编辑」按钮；底部「仅本次会话保留」与「调整条数」入口；清空历史有回执；历史保留上限实时生效；载入编辑会清 pending 防旧结果覆盖。

**非目标**：不修改 `OcrMetrics`/计时实现（T06A）；不重写主窗口四段布局（T03B 已定，你插入抽屉槽位即可）；不改反馈/生命周期核心逻辑（T04B；仅在合并时把 `record_history` 升级为带 metrics/时间并适配其 `receive`）；不做设置模态本身（「调整条数」跳到设置请求由 `Layer` 打开，若设置模态未支持定位到数据分组，打开设置并滚动/聚焦到历史条数字段的逻辑可简化并在报告说明）；不改 `panels/settings_modal.rs`/`legacy_modal.rs`（T07B）；不改 `widgets/**`/`theme.rs`/`state.rs`/`core`。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md`（§2.3 `local_now`、§2.6 `OcrMetrics`、§2.7 历史、§2.8 复制收口）、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_DESIGN.md` §2.4（抽屉规格）、§4（按钮/条目）、§5（清空/空状态）、§6（≥720 并排 288、560–719 覆盖层 min(288, 窗口宽-32)）、§7.3（抽屉实现要点：工作区自绘两栏最稳妥）；`preview.html` C 段。
3. 代码（以 G3 合入后的最新源码为准）：
   - `apps/desktop/src/main.rs:315-353`（`receive` 中历史写入、`trim_history`）、`main.rs:120-121`（`history: VecDeque<String>`）、`main.rs:416-436`（旧历史 `egui::Window`，仍在 `windows()` 中）、`main.rs:1060-1095`（历史上限用例）、`main.rs:355-364`（`windows()` 开头）
   - `apps/desktop/src/state.rs`（`Layer`，`open_settings` 等由 T07B 加在 `main.rs`；若已有 `open_settings` 则用其打开设置并尽量定位数据分组）
   - `apps/desktop/src/theme.rs`（`DRAWER_WIDTH`、令牌）、`apps/desktop/src/widgets/**`（按钮/图标按钮/空状态/Kbd 等实际 API）
   - `crates/windows-platform/src/clock.rs`（`local_now() -> LocalDateTime`）
   - `apps/desktop/src/panels/{header,action_bar,editor_card}.rs` 与 `panels/mod.rs`（T03B 产物：抽屉槽位/工作区两栏的实际结构，按注释 `INTEGRATION(T06B)` 接入）
4. 测试资料：`main.rs:1060-1095`（`history_keeps_twenty_successful_snapshots_and_ignores_invalid_results`、`lowering_history_limit_keeps_newest_entries_before_next_result`）、`main.rs:762-783`（复制全部/OCR 结果用例可参考）、`harness_for`/`drop_file`/`pump_until`/`copied_text`/`click_and_collect_copy`、`stub_engine`/`result_with_text`。

## 3. 职责边界

**必须做**
- 新增 `apps/desktop/src/history.rs`（W0 占位替换）：
  - `HistoryEntry { text: Arc<str>, metrics: OcrMetrics, at: Instant, local: LocalDateTime }`（字段按契约，可加 `id` 等私有/附加字段，`Clone` 必须）。
  - `HistoryAction { Load(usize), Copy(usize), Clear, AdjustLimit }`（或契约等价；索引语义在 rustdoc 写明：0 = 最新一条？建议对外按显示顺序索引并测试）。
  - `pub fn format_relative(now: Instant, now_local: LocalDateTime, entry: &HistoryEntry) -> String`：`<60s` → 「刚刚」；同一本地日期 → `HH:MM`；昨天 → 「昨天 HH:MM」；更早 → `MM-DD`（跨年可 `YYYY-MM-DD` 或 `MM-DD`，实现内固定并测试）。纯函数无 IO，可注入时间。
  - 可选纯函数：`format_duration(ms: u64) -> String`（如 `0.72 s`：<1s 保留 2 位小数、≥1s 保留 2 位或 1 位，规则固定在 rustdoc 和测试中，设计稿示例 0.72 s）。
  - 摘要函数（截断到 N 字符加省略号，CJK 按字符计数）与单元测试。
- 新增 `panels/history_drawer.rs`（W0 空占位替换）：
  - `pub fn show(ui: &mut egui::Ui, entries: &[HistoryEntry], now: Instant, now_local: LocalDateTime) -> Option<HistoryAction>`；渲染标题「识别历史」+ 条数 + `清空` 按钮、条目卡片（摘要两行、相对时间、`N 字`、耗时、`复制`、`载入编辑` 按钮）、空状态（无历史时的简短提示）、底部「仅本次会话保留」+ `调整条数` 按钮；宽度由调用方约束为 `theme::DRAWER_WIDTH`（288）。
  - 所有按钮用 `widgets` 组件/图标按钮（纯图标需 Tooltip + AccessKit 名）；列表可滚动（`ScrollArea::vertical`）。
- `main.rs` 集成：
  - `history: VecDeque<HistoryEntry>`（新→旧或旧→新顺序与现有测试一致；现有 `VecDeque` 用 push_back + trim front，保持同样顺序假设并在测试中锁定）。
  - 写历史唯一入口 `record_history(&mut self, text: Arc<str>, metrics: OcrMetrics)`：记录 `at = Instant::now()`、`local = tianruo_windows_platform::local_now()`；`trim_history()` 按 `settings.history_limit` 保留最新（行为与现有测试一致）。
  - 合并注意：你的分支基于 G3（`receive` 仍是旧版字符串历史逻辑或已由 T07B 改过？以 G3 实际代码为准）。合入 T04B 后，主代理/你需把 T04B 的 `record_history(&mut self, text: &str)` 升级为上述带 `Arc<str>` + `OcrMetrics` 的签名并更新其唯一调用点（T04B 会在报告标 `INTEGRATION(T06B)`）。若你需要在分支上单独通过测试：先在 G3 基线上把 `receive` 的写入改为新入口并让全部既有历史/OCR 测试通过，报告写明合并 T04B 时需要调整的函数名与位置。
  - 布局接入：T03B 的 `panels/main_window`/`editor_card`/`action_bar` 中应留有抽屉槽位（`INTEGRATION(T06B)`）或 `show_history` 开关。按 T03B 实际结构：≥720 时工作区两栏（编辑卡片 + 右侧 288px 抽屉，编辑区最小保留 340px）；`560 <= width < 720` 抽屉为覆盖层（宽 `min(288, width-32)`，用 `Area`/`Window` 或 `egui::Area` 对齐右侧，不挤占编辑区）；`< 560` 同样覆盖式（宽 `min(288, width-24)` 或按 UI_DESIGN §6 实际规则）。抽屉开关仍由 `show_history` 控制（点击操作栏「历史」切换）；打开设置/导入模态（`layer != None`）时自动关闭历史（`show_history = false`），打开历史不改变 `layer`（若 `layer != None` 则先关闭模态再打开历史，按设计"同一时刻只允许一个次级层"执行并测试）。
  - 动作处理：`Copy(i)` → `ctx.copy_text(entry.text)` + toast「已复制 N 个字符」（走 `Desktop::copy_with_toast`，T04B 合入后存在；若 G3 基线无该函数，先临时 `ctx.copy_text` 并在报告标 `INTEGRATION(T04B)`）；`Load(i)` → 把文本写入编辑区、`reset_editor = true`、清 `search`/选区、清 `pending`（防旧结果覆盖：参考既有规则 `main.rs:171`/编辑清 pending 测试）、关闭或不关闭抽屉按设计（保持打开以便连续取用，明确决定并测试）并给 toast「已载入编辑」；`Clear` → 清空 `history` 并 toast「已清空历史」；`AdjustLimit` → 打开设置（`open_settings()` 或切 `show_settings`/`Layer::Settings`）并尽量滚动到「历史保留条数」字段（若 T07B 的模态提供锚点/聚焦 API 则调用，否则打开设置即可并注释）。
  - 移除旧历史 `egui::Window` 渲染（`main.rs:416-436` 区域），从 `windows()` 中删除该块（与 T07B 共处 `windows()`：合并顺序 T07B(W3) 已先合入，按最新 `windows()` 代码删除历史窗口部分，保留设置/导入模态调用）。
  - 当 `settings.history_limit` 被修改保存后（T07B 模态保存）历史条数应及时裁剪：在动作/保存回调处调用 `trim_history()`；如你无法改模态文件，就在 `logic()` 每帧检测 `history.len() > limit` 时调用 `trim_history()`（幂等且简单，优先此方案）。
  - 复制/载入/清空产生的 toast 与 T04B 统一：优先使用 `Desktop::copy_with_toast` 与 `ToastState::show`；注意 **T06B 与 T04B 分支基于同一 G3 基线，G3 上尚无 `copy_with_toast`/`toast` 字段**。为保证你的分支可独立编译：请在 `main.rs` 中以 `#[cfg(test)]` 之外的实际方法名 `copy_with_toast` 自行实现最小版本（`ctx.copy_text` + 若 `toast` 字段不存在则加一个 `toast: ToastState` 字段并调用 `toast.show`）——**风险**：会与 T04B 同名重复。**采用方案**：G3 基线尚无 toast 字段，本任务先把复制动作走 `ui.ctx().copy_text(...)` 并在报告精确列出需要替换为 `copy_with_toast` 的调用位置（`INTEGRATION(T04B)`），toast 文案输出在报告中写明预期；主代理在 G4 合并 T04B 后统一替换（与 G4 检查清单一致）。若 G3 实际已带 toast（若 T04B 提前合入），则直接使用。

**不得做**
- 不改 `theme.rs`/`widgets/**`/`state.rs`/`OcrMetrics` 定义/`history_limit` 语义/`settings.rs`/`legacy_config.rs`/`panels/settings_modal.rs`/`legacy_modal.rs`/`feedback.rs`（T04B）/`header.rs`/`action_bar.rs`/`editor_card.rs`（T03B，除非槽位注释明确指向你需要改的那几行，并保持最小 diff；若必须改，报告写明并用 `// INTEGRATION(T06B)` 标出）。
- 不把历史持久化到磁盘（设计「仅本次会话保留」）；不改 OCR/取消/错误语义；不新增依赖（`Arc`/`Instant` 用 std）。
- 不删除现有历史上限/无效结果用例的行为断言；不放宽过期结果过滤语义。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `apps/desktop/src/history.rs`、`apps/desktop/src/panels/history_drawer.rs` |
| 允许写入（最小接线） | `apps/desktop/src/main.rs`：`history` 字段（120 附近）、`record_history`/`trim_history`、`receive` 中历史写入调用（合入时与 T04B 对齐）、`windows()` 中删除旧历史窗口（416–436 附近）与抽屉调用、`Desktop` 视图字段（`show_history` 已有）、必要时 `logic()` 中 trim 检查与抽屉 `now` 计算、测试段；`panels/mod.rs` 仅追加再导出；T03B 留下的抽屉槽位处的最小接线（保持最小 diff 并注释） |
| 只读 | `state.rs`、`widgets/**`、`theme.rs`、`panels/{header,action_bar,editor_card,feedback}.rs`（除槽位行）、`settings.rs`、`legacy_config.rs` |
| 禁止触碰 | `docs/`、`Cargo.toml`/`Cargo.lock`、`crates/**`（`clock.rs` 是 T03A 的，只读）、其它任务拥有的文件 |

## 5. 实现要求

1. `HistoryEntry.text` 必须为 `Arc<str>`：`receive` 成功路径生成一份 `Arc<str>` 共享给历史；编辑区仍需 `String` 时再从 `Arc` 复制一次（可接受，但不要把历史里的整串再克隆给 `history` 以外的长存结构）。测试可断言 `Arc::strong_count`/`Arc::ptr_eq` 或仅代码审查+报告说明。
2. 时代入点：`local_now()` 每次写入历史时调用一次；`format_relative` 的「今天/昨天」基于 `LocalDateTime` 的 `year/month/day` 比较（纯函数实现 `is_same_day`/`is_yesterday`，注意跨月/跨年/闰年），单元测试覆盖：刚写(<60s)→刚刚；同日 5 分钟前→HH:MM；昨天→昨天 HH:MM；跨年/跨月；时钟回拨（now 早于 entry.at）不得 panic（按「刚刚」或 `HH:MM` 处理并测试）。
3. 索引与顺序：对外 `HistoryAction::{Load, Copy}(usize)` 的索引与 `entries` 切片顺序一致（建议 0 = 最新，渲染列表从上到下即最新在上，与设计稿一致）；`trim_history` 保留最新 N 条。
4. 载入编辑：设置 `self.text = entry.text.to_string()`、`reset_editor = true`、清 `search`（`editor.rs` 现有 reset 语义：参考 `main.rs:171` 注释与 `editor.rs` `reset`）并清 `pending`（旧结果不得覆盖载入内容）；有测试验证：载入后立刻到达旧 generation 结果被忽略。
5. 抽屉渲染与无障碍：每个条目按钮文本 `复制`/`载入编辑` 可查（多条时用 `get_all_by_label` 或限定作用域）；清空按钮 `清空`；底部 `调整条数`；空状态文案明确（如「暂无识别记录」），不展示旧浮动窗。
6. 保留既有可查询文案：`识别历史`、`清空历史`（旧测试可能使用 `清空历史`；新按钮设计稿是 `清空`——若改用 `清空` 需同步更新 `main.rs` 旧历史用例并列出映射，优先保留旧可查询文案 `清空历史` 作为按钮名/无障碍名以降低断裂，按钮视觉可短，但契约 §3 已列 `清空历史` 保留，按契约执行：按钮文本/无障碍名用 `清空历史` 或同时满足）。
7. 抽屉宽度与响应式：`set_size(720,520)` 下打开抽屉断言宽 288 且编辑区宽 ≥ 340；`set_size(600,480)` 下抽屉为覆盖层、宽 ≤ `min(288, 600-32)`，编辑区未被压到 `<340`（按断点规则：560–719 为覆盖式）；`set_size(420,360)` 不 panic、抽屉可用可关闭。

## 6. 测试要求与测试资料

- `history.rs` 单测（纯逻辑）：
  - `format_relative` 5 种情形（刚刚/同日分钟补零 HH:MM/昨天/更早/时钟回拨）与跨年边界。
  - `format_duration`：0ms、720ms → `0.72 s`、1000ms、1234ms、整秒规则。
  - 摘要截断：短文本不变、长中文按字符截断并加 `…`、含换行折叠。
- kittest（`main.rs` 测试段或 `history.rs`/`history_drawer.rs` 内独立 harness）：
  - OCR 完成后 `history` 含 1 条：字数/行数与 metrics 一致、本地时间存在；打开历史入口后抽屉显示摘要、`N 字`、耗时、`复制`、`载入编辑`；点 `复制` 收到剪贴板命令（及合入后 toast）；点 `载入编辑` 文本替换、清 pending（再投递旧 generation 结果被忽略）；点清空后列表空且出现空状态。
  - 上限：设置 `history_limit=3` 后完成 5 次 OCR，抽屉仅显示最新 3 条；调低上限（修改 `settings.history_limit` 触发保存/`logic` 检查）后条数及时裁剪（扩展现有 `lowering_history_limit_keeps_newest_entries_before_next_result`）。
  - 响应式：720×520 抽屉宽 288 且编辑区宽 ≥340；600×480 覆盖层（抽屉 `rect().width() <= 288` 且编辑区仍可查询 `复制全部`）；420×360 可开关。
  - 互斥：设置/导入模态打开时历史自动关闭（若 T07B 的 `Layer` 已接入）；打开历史时若模态存在则模态被关闭（按 §3 决定实现并测试）。
  - 旧历史窗口已移除：不存在旧的 380 宽浮动窗标题节点（`识别历史` 只出现于抽屉作用域）。
- 更新既有：`history_keeps_twenty_successful_snapshots_and_ignores_invalid_results`（按新模型/文案同步，保留原语义：无效/过期结果不入历史）；`lowering_history_limit_...`（如入口改变则改查询方式）。
- 命令：

```bash
cargo fmt --all -- --check
cargo test -p tianruo-desktop --locked
cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

- 至少 2 条关键用例反向验证（如载入编辑不清 pending 导致旧结果覆盖用例变红、trim 逻辑失效导致上限用例变红）。

## 7. 文档要求

- `history.rs` / `history_drawer.rs` 模块注释：条目模型、索引语义、相对时间规则、抽屉与断点宽度规则、给主代理的 `INTEGRATION(T04B)` 位置清单。
- `main.rs` `record_history`/`trim_history` rustdoc/注释更新。
- 不修改 README/HANDOFF；不新增零散文档。

## 8. 验收标准

- [ ] `history.rs` 与 `history_drawer.rs` 完成；历史条目含 `Arc<str>`、`OcrMetrics`、`Instant`、`LocalDateTime`；相对时间/耗时格式化纯函数测试通过。
- [ ] 右侧 288px 抽屉（窄窗覆盖层）替代旧浮动窗；条目复制/载入编辑/清空/调整条数可用；载入编辑清 pending；上限实时生效；空状态存在。
- [ ] `main.rs` 历史字段与 `record_history`/`trim_history` 升级完成；旧历史上限用例与过期结果语义测试保持通过（含改写后的断言）。
- [ ] 响应式三档抽屉几何断言通过；`cargo fmt --all -- --check`、`cargo test -p tianruo-desktop --locked`、`cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 全绿。
- [ ] 至少 2 条关键用例反向验证；diff 未越过 §4；分支可基于 G3 独立编译测试；按七项格式汇报。

## 9. 输出与汇报格式

七项格式；「变更摘要」给出：`HistoryEntry`/`HistoryAction`/`show` 最终签名、条目顺序与索引约定、给主代理合并 T04B 时的适配点（`record_history` 签名、`receive` 写入位置、替换 `copy_text` 为 `copy_with_toast` 的位置）、被更新文案映射表；「未完成/风险」注明 Windows 实机未验收与任何简化（如 `调整条数` 仅打开设置未精确定位）。
