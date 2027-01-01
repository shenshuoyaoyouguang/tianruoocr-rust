# T02 · 可复用组件库 `widgets/`

| 字段 | 值 |
|---|---|
| 子任务 ID | T02 |
| 波次 / 可并行对象 | W2，可与 T03A / T04A / T06A / T07A 并行 |
| 分支 / worktree | `feat/t02-widgets`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P0 · L（2–3 人日） |
| 前置依赖 | T01（theme 已合入 integration，可直接引用令牌常量） |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T2；规范 `UI_DESIGN.md` §4、§5、§7.3、§7.4；契约 `CONTRACTS.md` §2.2 |

## 1. 角色与目标

你是本仓库的 Rust/egui 组件工程师，只负责 **T02：在 `apps/desktop/src/widgets/` 落地一套语义化、可访问、可单测的通用组件**，供后续 T03B/T04B/T06B/T07B 调用。
交付后：Button（4 变体 × 3 尺寸 + Toggle + 图标按钮）、StatusPill、AlertBanner、Toast、Kbd、Tooltip、基础表单控件齐备，界面代码不再直接拼裸 `egui::Button` 的颜色/尺寸。

**非目标**：不重排主窗口、不改 `main.rs` 的 `ui()`/逻辑（T03B/T04B）；不定义 `state.rs` 的业务状态机（T04A）；不写颜色字面量（只读 `crate::theme::*`）；不新增依赖（`Cargo.toml` 不改）；不改现有测试断言的语义。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md` §1/§2.1/§2.2/§4、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_DESIGN.md` §3（令牌）、§4（14 个组件规格）、§5（状态与交互）、§6（断点）、§7.3（组件 API 与绘制要点）、§7.4（无障碍与文案）。
3. 代码：`apps/desktop/src/theme.rs`（T01 产出，先读实际导出的常量与自定义 TextStyle）、`apps/desktop/src/main.rs:1-8`（已存在的 `mod widgets;` 声明，不要重复添加）。
4. 测试资料：`egui_kittest =0.38.1`（仅 `eframe` feature）的现有用法见 `main.rs:582-586` 与 `main.rs:663-680`（`pump_until`）；`Harness::builder().allow_missing_glyphs().build_eframe(...)`；kittest 查询 API：`get_by_label`/`get_by_label_contains`/`get_by_role`/`get_all_by_role`，节点 `.click()`/`.rect()`/`.accesskit_node().is_disabled()`。egui 0.38.1 使用 `CornerRadius`、`StrokeKind`、`Frame::shadow(Shadow{..})`、`egui::Modal`。

## 3. 职责边界

**必须做**
- `widgets/mod.rs` 与子模块：`button.rs`、`pill.rs`、`banner.rs`、`toast.rs`、`kbd.rs`、`form.rs`、`tooltip.rs`（或合并到 `mod.rs`）、`icons.rs`（占位可用文字/内置符号，禁止引入字体或二进制图标文件）；`mod.rs` 重导出主要类型与函数。
- 实现 `CONTRACTS.md` §2.2 列出的最低 API；实现的最终签名以本任务 PR 的 rustdoc 与 `mod.rs` 重导出为准（下游在本任务合入后读源码适配）。
- 每个组件写 rustdoc（状态、尺寸、无障碍行为）与 `#[cfg(test)]` 组件测试。
- 在 `widgets/` 内不出现 `Color32::from_rgb(`/`from_rgba_unmultiplied(`（测试断言像素/令牌值除外），一律引用 `theme::*`。

**不得做**
- 不修改 `theme.rs`（如发现缺少令牌，在报告里写 `CONTRACT_CHANGE_REQUEST` 并在本地先用 theme 中已有的或 `theme.rs` 允许的派生方法，不私自新写颜色常量；若必须暂时使用局部常量，必须集中为一个 `const` 并注明待迁移，且主代理优先要求 T01 补令牌）。
- 不改 `main.rs`（除 `mod widgets;` 已存在，无需修改）；不改 `editor.rs`/`settings.rs`/`shell.rs`；不改 `Cargo.toml`。
- 不实现业务状态派生（如「何时显示哪个 Alert」）——那是 T04A/T04B；组件只接收语义参数。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `apps/desktop/src/widgets/**`（含 `mod.rs` 与新增子模块、组件内测试） |
| 允许写入（最小） | 无（`main.rs` 的 `mod widgets;` 由 W0 基线预置） |
| 只读 | `theme.rs`、`main.rs`、其余全部 |
| 禁止触碰 | `docs/`、`Cargo.toml`/`Cargo.lock`、其它任务拥有的文件 |

## 5. 实现要求

1. **Button**：`button(ui, label, kind, size)` 及 `primary_button` / `secondary_button` / `ghost_button` / `toggle_button` / `icon_button`。尺寸 lg 36 / md 32 / sm 28（取 `theme` 按钮高度常量或 §3.4 数值）；状态：默认/悬停（`PRIMARY_700`）/按下（`PRIMARY_800`）/禁用/焦点（2px `FOCUS_RING` 外环 offset 1）；`egui::Button::fill` 不区分悬停/按下时用 `ui.interact(rect, id, Sense::click())` 自绘或按 response 选色，但必须返回可用的 `Response`（点击判定、`widget_info` 可访问性）。`icon_button` 的 AccessKit 名 == `tooltip` 参数，且 `on_hover_text` 相同文案，热区 ≥ 32×32。禁用态要保留可查询标签且 `accesskit_node().is_disabled()` 为 true。
2. **StatusPill**：`PillState` 5 态；`status_pill(ui, state, label, detail, compact)`；Busy 可选 spinner，detail 用等宽小字；compact 时只显示圆点 + 状态词，detail 放 Tooltip；整颗胶囊用 `widget_info` 暴露 `label` + `detail`（如 `format!("{label} {detail}")` 便于测试命中）；配色按 `UI_DESIGN.md` §4 状态胶囊表。
3. **AlertBanner**：`BannerKind` 4 语义；结构含可选标题、正文、`mono_paths` 等宽路径滚动区（`ScrollArea` 限制高度/横向滚动，不撑宽父容器）、`actions` 按钮（`primary` 决定主次）、`dismissible` 关闭按钮（AccessKit 名「关闭」/「关闭提示」非空）；返回 `BannerOutcome::{None, Action(idx), Dismissed}`；长文本/长路径必须在 420px 容器内不溢出。
4. **Toast**：`ToastState` 默认 1800ms；`show` 覆盖旧消息并重置计时；`visible_at(now: Instant) -> Option<&str>` 为纯函数；`paint(&mut self, ctx)` 用底部居中的 `Area`（`Order::Foreground`，底部偏移约 -26）并在可见时请求重绘（剩余时间）；提供 `ToastKind` 4 种语义（Info/Success/Error/Warning 或按契约最小 3 种 + 映射）。`ToastState` 不依赖 `Desktop`。
5. **Kbd / Tooltip**：键帽（11/16 等宽、`R_XS` 圆角、`BORDER` 描边）通过 `Label`/`widget_info` 暴露文本；Tooltip 统一风格与延迟（egui `on_hover_ui` + 400ms，若 egui 延迟机制不满足则自管计时但需可测试）。
6. **Form 控件**（供 T07B）：`form_row`（108px 定宽左标签 + 右侧控件 + 可选帮助文案 + 可选「需重启」徽标；容器宽度 < 560 时自动改为标签在上）、`switch`（36×20 自绘或可访问性完备的开关，状态可被测试读取：AccessKit `Toggled`/名称）、`segmented`（3 选 1，含标题 + 小字档位）、`number_input`（整数范围 + 越界不 panic，返回是否变更）。每个都要有 AccessKit 名或 `labelled_by` 关联。
7. **不依赖 `Desktop`**：组件 API 不接收 `&mut Desktop`；只接收语义值/回调/`&mut` 本地状态。
8. **egui 0.38.1 编译验证**：自绘控件使用 `painter.rect_filled/rect_stroke(StrokeKind::Inside)`、`ui.allocate_exact_size`、`ui.interact`；如遇 API 差异以实际编译结果调整。

## 6. 测试要求与测试资料

- 在 `apps/desktop/src/widgets/` 内建测试模块（可用 `Harness::builder().allow_missing_glyphs().build_egui(...)` 或 `Harness::new_ui`，按 kittest 0.38 实际 API；若只能 `build_eframe`，可构造最小 `eframe::App` 测试壳，但不得改动 `main.rs`）。每个组件至少 1 个用例，建议清单：
  - Button：各变体可渲染、点击回调/返回值触发、禁用态不可点击且 `is_disabled()`、icon_button 的 AccessKit 标签 == tooltip、min 32×32 热区（`rect()`）。
  - StatusPill：5 态可渲染；compact 与完整态文案/节点存在性；Busy+detail 文案可查。
  - AlertBanner：4 语义 + 操作按钮返回 `Action(idx)` + 关闭返回 `Dismissed`；420px 宽容器下放置 120+ 字符长路径，断言关闭/操作按钮仍在 `max_rect` 内、无水平溢出（`node.rect()`）；等宽路径文本可查。
  - Toast：`visible_at` 纯函数覆盖 0s 可见、1799ms 可见、1800ms 消失、重复 `show` 重置；覆盖旧消息只保留 1 条；不依赖真实 1.8s sleep。
  - Kbd/Form：键帽文本可查；switch 切换后状态变化可断言；segmented 选择切换；number_input 边界钳制/无效输入不 panic；窄容器下 form_row 上下布局（标签与控件 rect 的 y 关系）。
- 运行：

```bash
cargo fmt --all -- --check
cargo test -p tianruo-desktop --locked
cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings
```

- 反向验证至少 1 条（如删掉 icon_button 的 `widget_info` 后无障碍断言变红）。

## 7. 文档要求

- `widgets/mod.rs` 模块文档：组件清单、设计令牌依赖、无障碍约定（每个纯图标按钮必须有 AccessKit 名）、测试构造方式。
- 每个公共项 rustdoc：参数语义、尺寸、状态、返回含义。
- 不修改 README/HANDOFF（由集成任务统一）；不新增零散 Markdown。

## 8. 验收标准

- [ ] `widgets/` 内所有契约要求的组件与函数均存在且被 `mod.rs` 重导出，rustdoc 完整。
- [ ] 每个组件至少 1 个 kittest 用例通过；禁用/悬停/焦点/无障碍名/Toast 计时/长路径不溢出均有断言。
- [ ] `widgets/` 中无字面色值（测试/`Color32::WHITE|TRANSPARENT` 例外），全部来自 `theme`。
- [ ] `cargo fmt --all -- --check`、`cargo test -p tianruo-desktop --locked`、`cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings` 全绿。
- [ ] 至少 1 条关键用例做过反向验证；diff 仅限 `apps/desktop/src/widgets/**`；七项格式汇报。

## 9. 输出与汇报格式

七项格式，其中「变更摘要」必须附**最终公共 API 清单**（函数/类型签名列表，供 T03B/T04B/T06B/T07B 直接引用）；「未完成/风险」注明 egui 自绘的键盘焦点/IME 交互是否只做了基础验证（需 Windows 实机确认的列出）。
