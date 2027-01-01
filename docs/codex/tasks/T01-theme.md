# T01 · 设计令牌与全局视觉注入

| 字段 | 值 |
|---|---|
| 子任务 ID | T01 |
| 波次 / 可并行对象 | W1，可与 T05 / T08 / T10 并行 |
| 分支 / worktree | `feat/t01-theme`（由主代理创建；禁止合并/推送 integration） |
| 优先级 / 复杂度 | P0 · M（1–2 人日） |
| 前置依赖 | W0 基线（占位 `theme.rs` 与 `mod theme;` 已存在） |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T1；规范 `UI_DESIGN.md` §3、§6、§7.2 |

## 1. 角色与目标

你是本仓库的 Rust 桌面工程师，只负责 **T01：落地设计令牌体系并把它注入 egui 全局样式与主窗口规格**。
交付后：应用默认浅色主题、窗口 720×520 / 最小 420×360，所有后续 UI 任务可直接引用 `theme` 常量，且界面代码无需再写魔法色值。

**非目标**：不实现任何组件（T02）、不改主窗口布局/工具栏（T03B）、不重绘托盘图标（T08）、不做深色主题切换入口（v1 仅锁定浅色）。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md` §1/§2.1/§4、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_DESIGN.md` §3.1–§3.4（令牌数值）、§6（响应式与窗口规格）、§7.2（theme.rs 参考实现）。
3. 现有代码：`apps/desktop/src/main.rs:1-42`（`main` / `NativeOptions`）、`main.rs:133-151`（`Desktop::start`）。
4. 测试资料：`apps/desktop/src/main.rs:560-1455` 现有 kittest 用例（`harness_for` 在 582–586，使用 `.allow_missing_glyphs()`）。

## 3. 职责边界

**必须做**
- 填充 `apps/desktop/src/theme.rs`：令牌常量、`pub fn apply(ctx: &egui::Context)`、对比度/常量单测、模块 rustdoc。
- 在启动路径调用 `theme::apply`（`run_native` 的闭包用 `cc.egui_ctx` 调用，或首帧幂等调用；二选一并注释）。
- 把窗口默认/最小尺寸改为 `WINDOW_DEFAULT` / `WINDOW_MIN`。

**不得做**
- 不改 `Desktop` 的状态机、字段语义、`ui()` 布局；不改其它模块文件；不改 `Cargo.toml`。
- 不内嵌字体文件；不新增依赖；不实现深色主题 UI 开关。
- 不顺手删改现有测试断言（若主题影响某断言，先确认原因并在报告中说明）。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `apps/desktop/src/theme.rs` |
| 允许写入（最小接线） | `apps/desktop/src/main.rs`：仅 `main()`（21–42 行）与 `Desktop::start`（133–151 行，如需首帧注入） |
| 只读 | 其余全部 |
| 禁止触碰 | `docs/`、其它任务拥有的文件、`Cargo.toml`/`Cargo.lock` |

## 5. 实现要求

1. 常量名与数值严格按 `CONTRACTS.md` §2.1 与 `UI_DESIGN.md` §7.2 参考实现；补齐 §3 中参考代码未覆盖的令牌（`OVERLAY_DIM`、`MATCH_BG`、`MATCH_CURRENT_BG`、焦点环、间距、按钮高度），在模块文档顶部列表说明。
2. `apply(ctx)`：`ctx.set_theme(egui::Theme::Light)` + `Visuals::light()`、`widgets` 各交互态、`Spacing`、`TextStyles`（含 `style_editor()` 15/26 与 `style_dialog_title()` 17/24；`Heading` 17/24 或按 §3.2 统一并在文档注明）；幂等、可在首帧或启动闭包调用。
3. 字体只依赖 `default_fonts` + `system_fonts`，不写 `include_bytes!`；如系统字体提供者表现不足，仅允许在 `theme.rs` 里追加 `FontFamily` 名称列表，不新增 asset。
4. 主窗口：`.with_inner_size(WINDOW_DEFAULT).with_min_inner_size(WINDOW_MIN)`；在注释中说明 egui 尺寸为逻辑点，由 `pixels_per_point` 放大（勿手工乘 DPI）。
5. 新增任何界面代码都不允许写 `Color32::from_rgb` 字面色值；`theme.rs` 内部与测试除外。

## 6. 测试要求与测试资料

- `theme.rs` 内 `#[cfg(test)]`：
  - 令牌值断言（关键 hex 与 `UI_DESIGN.md` 一致，含 `OVERLAY_DIM`、`MATCH_BG`、`MATCH_CURRENT_BG`）。
  - WCAG 2.1 相对亮度/对比度纯函数测试：`TEXT_PRIMARY/SECONDARY/TERTIARY` 对 `SURFACE` 与 `CANVAS` ≥ 4.5:1；`PRIMARY_600` 对白字 ≥ 4.5:1（若某令牌按设计仅用于大字/图形，测试注明并断言 ≥ 3:1）。
  - `apply` 冒烟：`let ctx = egui::Context::default(); theme::apply(&ctx);` 后 `ctx.style().visuals.dark_mode == false`，`panel_fill == CANVAS`，`spacing.interact_size` 与 `text_styles` 含 `style_editor()`/`style_dialog_title()`。
- 回归：`cargo test -p tianruo-desktop --locked`（现有 48+ 用例不得因主题注入失败；kittest 缺字形由 `allow_missing_glyphs` 兜底）。

```bash
cargo fmt --all -- --check
cargo test -p tianruo-desktop --locked
cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings
```

## 7. 文档要求

- `theme.rs` 模块头注释：令牌来源（UI_DESIGN.md §3/§7.2）、单位、修改令牌时需同步更新的测试。
- 不需要改 `README.md` / `HANDOFF.md`；不新增零散 Markdown。

## 8. 验收标准

- [ ] `theme::apply` 在启动路径被调用；默认窗口 720×520、最小 420×360。
- [ ] 全部令牌与设计稿一致，对比度单测通过；`apply` 冒烟测试通过。
- [ ] `cargo fmt --all -- --check`、`cargo test -p tianruo-desktop --locked`、`cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings` 全绿。
- [ ] `theme.rs` 之外无新增字面色值（`git diff` 人工确认）。
- [ ] 至少 1 条关键测试做过反向验证（如临时把 `PRIMARY_600` 改错，断言测试变红）。
- [ ] `git diff --name-only` 仅含允许文件；按 §9 七项格式汇报。

## 9. 输出与汇报格式

按 `CONTRACTS.md` / `SUBTASK_TEMPLATE.md` §9 七项：分支与提交、变更摘要、文件清单、测试命令与结果、覆盖矩阵（公共项/令牌 → 测试名）、未完成/风险（注明未做实机 GUI 启动验收，仅 kittest + 常量测试）、`CONTRACT_CHANGE_REQUEST`（无则写「无」）。提交前执行 `MERGE_GATE.md` §1 Gate S。
