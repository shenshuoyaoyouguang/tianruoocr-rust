# T07B · 设置与旧版参数导入模态（480px）+ 次级层互斥接线

| 字段 | 值 |
|---|---|
| 子任务 ID | T07B |
| 波次 / 可并行对象 | W3，可与 T03B 并行 |
| 分支 / worktree | `feat/t07b-config-modals`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P1 · L（2–3 人日） |
| 前置依赖 | G2：T01、T02（widgets/表单控件）、T03A（`pick_directory`、`pick_legacy_config_file`）、T07A（`Settings` 校验/warnings API、`legacy_config` 编码与对比数据）均已合入 |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T7（UI 部分）；规范 `UI_DESIGN.md` §2.4、§4、§5、§7.3；契约 `CONTRACTS.md` §1/§2.2/§2.3/§2.4/§2.7/§3 |

## 1. 角色与目标

你是本仓库的 egui 界面工程师，只负责 **T07B：把设置与「导入旧版 OCR2 参数」从浮动 `egui::Window` 改成 480px 居中模态（同一模态骨架），实现分组表单、脏数据/重启标记、保存/取消/恢复默认、旧版参数对比卡与就地错误提示，并用 `state::Layer` 实现次级层互斥**。
交付后：打开设置时自动关闭导入（反之亦然）；Esc/取消/关闭按钮工作；保存无效值不写盘且不关闭；保存成功有状态提示；导入只读、只应用当前会话并给反馈。

**非目标**：不修改 `state.rs` 的 `Layer` 定义（T04A 已定）；不改 `settings.rs` 的解析/校验实现（T07A 提供 API，你只消费；仅允许删除或替换 `Settings::ui` 包装函数若已无调用方）；不改 `legacy_config.rs` 解析（T07A）；不改主窗口四段布局/操作栏（T03B 并行）；不改 `feedback.rs`/历史（T04B/T06B）；不改 widget 组件内部（T02）。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md`、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_DESIGN.md` §2.4（次级层布局）、§3（令牌）、§4（表单控件规格）、§5（交互与文案）、§6（窄断点模态宽度/表单上下布局）、§7.3（模态参考：`egui::Modal` + `SHADOW_DIALOG` + `backdrop_color`）、§7.4（必须保留的文案：`保存设置`、`恢复默认`、`读取并预览`、`应用到当前会话`、`检测边长：旧版 0，已调整为上限 4000` 等）；`preview.html` F/G 段。
3. 代码（以 G2 合入后的最新源码为准）：
   - `apps/desktop/src/state.rs`（`Layer` 及转换函数）、`apps/desktop/src/theme.rs`（`MODAL_WIDTH`、阴影、令牌）、`apps/desktop/src/widgets/form.rs`（`form_row`/`switch`/`segmented`/`number_input` 最终 API）与 `widgets/button.rs`
   - `apps/desktop/src/settings.rs`（`Settings` 字段、T07A 新增的 `validate`/`dirty`/warnings/`load` API；旧 `ui()` 169–205 行）
   - `apps/desktop/src/legacy_config.rs`（`Preview`、T07A 新增对比数据/编码错误，`request`/`poll`/`apply_to`/`detection_limit`）
   - `apps/desktop/src/main.rs:138-144`（设置读取失败启动分支）、`main.rs:175-190`（`load_engine`）、`main.rs:355-437`（`windows()` 中旧设置/导入窗口、`settings_status`）、`main.rs:1096-1161`（现有设置/导入测试）、`main.rs:1230-1274`（加载重试测试）
   - `crates/windows-platform/src/dialog.rs`（`pick_directory`、`pick_legacy_config_file`）
   - 与 T03B 的边界：T03B 重写 `ui()` 但**保留 `self.windows(ui.ctx())` 调用**；因此你在 G2 基线（旧 `ui()`）上工作，只改 `windows()` 及其状态字段，不改 `ui()` 布局。合并冲突由主代理在合并 T03B 之后处理（把操作栏的布尔切换接到你的 `Layer` 方法）。
4. 测试资料：`main.rs:1096-1161`、`settings.rs:208-295`、`legacy_config.rs:185-383`；`harness_for`（main.rs:582）与 `scroll_to_me` 用法（main.rs:1112）。

## 3. 职责边界

**必须做**
- 新增 `panels/settings_modal.rs`、`panels/legacy_modal.rs`（G0 空占位替换），可共用 `panels/settings_modal.rs` 内的模态骨架或新建私有小模块（仅在本任务拥有的两个文件内，不改 `panels/mod.rs` 除追加再导出外）；或把共用骨架放在 `settings_modal.rs` 供 `legacy_modal.rs` 引用。
- `main.rs`：
  - 在 `Desktop` 中用 `state::Layer` 替换 `show_settings`/`show_legacy_import` 两个布尔的语义（可保留只读兼容字段吗？不允许——统一改为 `layer: Layer` 或保留 `show_*` 作为计算属性；`show_history` 仍保留给 T06B）。新增方法 `open_settings`、`open_import`、`close_layer`、`open_history`（如需要）。提供 Esc 关闭与互斥逻辑（调用 `state.rs` 的纯函数）。
  - `windows()` 中移除旧设置与旧导入的 `egui::Window`，改为调用 `settings_modal::show(ctx, ...)` / `legacy_modal::show(ctx, ...)`（仅当 `layer` 匹配时渲染）。
  - 启动读取设置：改用 T07A 的 warnings API（有 warnings 时记录到 `settings_status` 或 toast/模态内警告区；读取损坏已由 T07A 回退默认 + 备份，不强制弹窗；**保留** 旧行为中「读取失败仍提示」的合理等价：把 T07A 返回的 warnings 显示在设置模态顶部或状态栏）。
  - 「导入旧版参数」入口：本任务把旧入口从旧 `windows()` 迁移到设置模态「高级」区的按钮（如 T03B 合入后仍有「更多」菜单里的过渡入口，由主代理合并时改为调用 `open_import`）。
  - 设置保存/应用后调用既有逻辑：`self.settings = draft`；若 `history_limit` 改变调用 `trim_history`；模型/目录/线程变化仅提示重启生效（不自动重载，除非用户手动「重试加载模型」）；Toast 或状态文案「已保存，重启后生效」（按设计稿「已保存，重启后生效」/「已保存设置，重启后生效」两种文案保持一致，选一种并在测试与报告中写明）。
- 设置模态（480px；`available_width < 560` 时宽度 = 窗口宽 − 24、表单行上下布局，具体由 `widgets::form` 支持）：
  - 三段分组：识别引擎（模型档位 Segmented 轻量 tiny / 均衡 small / 精准 medium + 随选中变化的说明；模型目录输入 + 浏览…（`pick_directory`）+ 帮助文案 = 默认 exe 旁 `models/` 且 `TIANRUO_PADDLE_MODELS` 优先；CPU 线程数 0–256，0=自动；这三项显示「需重启」标记）；输出（自动复制、自动复制追加换行、识别后自动合并断行 三个 Switch + 说明）；数据（历史保留条数 1–1000 + 说明；「仅保留本次会话」）；高级（「从旧版天若 OCR 导入检测参数…」按钮）。
  - 底栏固定：左侧状态/脏数据提示（`dirty` 时如「有未保存的修改」）；右侧 `恢复默认`、`取消`、`保存设置`（主按钮）；`恢复默认` 仅重置草稿不立即写盘；`取消`/Esc/关闭按钮丢弃草稿并返回 `Layer::None`；保存校验失败时在字段下方就地显示错误、不关闭、不写盘。
  - 字段帮助与「需重启」绑定到具体字段（不是一句总说明）；模型目录输入框的 `labelled_by`/AccessKit 名保持可查（现有测试断言 `模型目录` 标签，见 `UI_DESIGN.md` §7.4）。
- 导入模态（同骨架、只读）：路径输入（占位 `输入旧版 Data/my.Config 的路径`）+ `浏览…`（`pick_legacy_config_file`）+ `读取并预览`；解析中状态；错误就地显示（T07A 返回的编码/XML/字段错误）；成功显示「已解析 N 项检测参数」+ 对比卡：每行 key 名、旧值、应用后值，`0 → 4000` 行标注「已调整为上限」并保留可查询串 `检测边长：旧版 0，已调整为上限 4000`（按 UI_DESIGN §7.4 要求原样保留，可加粗/高亮）；底栏 `取消`、`应用到当前会话`（无预览时禁用）；应用后写回当前会话的 `OcrOptions`（沿用现有 `apply_to`/engine.options 逻辑），关闭模态并给结果反馈（toast 或 status）。
  - 模态互斥：从设置模态点「导入…」切到导入模态；从导入返回/关闭后 `Layer::None`（是否回设置由设计决定：直接回 `None` 即可并注释）。
- 同步更新/改写 `main.rs` 中引用旧设置/导入窗口的测试（`settings_and_import_paths_are_named_and_actions_scroll_into_view`、`settings_and_legacy_windows_show_only_their_own_status` 等，改为新入口/新断言，但保留原验证目标：设置/导入可达、状态互不串、无同时打开）。

**不得做**
- 不修改 `state.rs` 的类型/函数（需要变更走 `CONTRACT_CHANGE_REQUEST`）；不重写 T07A 的解析/校验逻辑；不改 `widgets/**`（缺 API 用现有组件组合并在报告说明）；不改 `ui()` 主布局（T03B 负责）、`feedback.rs`（T04B）、`history_drawer.rs`（T06B）。
- 不引入新依赖；不改 `Cargo.toml`/`Cargo.lock`；不提交真实用户配置；测试使用临时目录/显式路径不污染 `%APPDATA%`。
- 不把模态做成旧的自由 `egui::Window` 浮动窗；必须用 `egui::Modal`（或 `Area` + `Order::Foreground` 遮罩，优先 `egui::Modal`）。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `apps/desktop/src/panels/settings_modal.rs`、`apps/desktop/src/panels/legacy_modal.rs`、`panels/mod.rs`（仅追加再导出） |
| 允许写入（最小接线） | `apps/desktop/src/main.rs`：`windows()`（355–437 行）、`Desktop` 中 `show_settings`/`show_legacy_import`/`settings_status`/`legacy_path`/`legacy_preview` 相关字段与 `start()` 中设置读取分支（138–151 附近）、新增 `open_settings`/`open_import`/`close_layer` 方法（靠近 240–313 区域）；测试段中设置/导入相关用例 |
| 允许写入（清理） | `apps/desktop/src/settings.rs`：仅 `Settings::ui` 函数（169–205 行）——当确认无调用方后可删除/替换；其它内容不得改 |
| 只读 | `state.rs`、`widgets/**`、`legacy_config.rs`、`settings.rs` 其余部分、`panels/header.rs`/`action_bar.rs`/`editor_card.rs`（T03B 并行产出，G2 基线里为空/不引用） |
| 禁止触碰 | `docs/`、`Cargo.toml`/`Cargo.lock`、`panels/feedback.rs`/`history_drawer.rs`、其它任务拥有的文件 |

> 与 T03B 并行：G2 基线上 `ui()` 仍是旧工具栏（含 设置/导入 old toggles）。你的分支只改 `windows()` 与状态字段，不改 `ui()`；若旧 `ui()` 里 `ui.toggle_value(&mut self.show_settings, ...)` 因字段替换而编译失败，可临时保留 `show_settings`/`show_legacy_import` 作为由 `layer` 派生的私有辅助（实现 `is_open()`/setter 语义），并把最终切换点标注 `INTEGRATION(T03B)` 供主代理合并后清理。**必须保证你的分支单独可编译通过测试。**

## 5. 实现要求

1. 模态宽度取 `theme::MODAL_WIDTH`（480）；窄断点（`ctx.screen_rect().width() < 560.0` 或 `available_width` 等价）宽度 = 窗口宽 − 24，表单行改上下布局（依赖 `widgets::form` 的响应式行为，按实际 API 使用）。
2. 草稿状态：`draft: Settings` 在打开设置时从 `self.settings` 克隆；比较 `draft.dirty(&self.settings)`；`恢复默认` 重置为 `Settings::default()`；保存时先 `validate`；成功后 `self.settings = draft` 并更新基线（`saved` 即 `self.settings`）；设置路径不合法时错误就地显示。
3. 模态打开时 Esc 关闭（`ctx.input(|i| i.key_pressed(Key::Escape))` 或 `Modal` 自带关闭逻辑），点击遮罩不关闭（避免误触），仅在取消/关闭/X 按钮关闭；关闭后焦点回到触发按钮（如 egui `Modal` 支持；不强制可测）。
4. 导入预览：复用 `legacy_config::Preview` 的异步请求/轮询逻辑（`request(path)` + `poll()`），模态打开时在 `windows()`/`logic()` 轮询更新状态（不要把阻塞 IO 放到 UI 绘制函数里）。错误文案必须回显具体原因/字段（沿用 T07A）。
5. `保存设置` 后若 `history_limit` 变化：调用 `self.trim_history()`（如存在）；状态区域显示保存成功文本与/或 toast（若用 `widgets::toast`，需在 `ui()` 外层绘制；由于 `ui()` 属 T03B，本任务可通过 `ctx` 在 `windows()` 末尾调用 `toast.paint(ctx)` 一次，或先用模态内状态文本，T04B 统一 toast 后再切换——二选一并注明）。
6. 全屏遮罩颜色用 `theme` 令牌或 `Color32::from_black_alpha(82)`（与 UI_DESIGN §7.3 一致；如 theme 无对应常量，允许该写法并在注释标注来源；其它颜色一律 theme 令牌）。
7. 可访问性：所有输入框有标签关联/占位与 `labelled_by`（`模型目录`、`旧版配置文件路径` 等）；模态标题（「设置」「导入旧版 OCR2 参数」）可被查询；按钮文本沿用契约表。

## 6. 测试要求与测试资料

- 新增 kittest（放 `main.rs` 测试段或面板模块内测试；优先用既有 `harness_for` 与 `stub_engine`）：
  - `settings_modal_opens_with_groups_and_restart_markers`：点击设置入口后模态标题可查；三段分组标题/说明与「需重启」标记出现；`模型目录` 标签可查。
  - `settings_cancel_discards_draft_and_save_persists`：修改档位/开关后点 `取消`，再次打开值恢复；修改后 `保存设置`，状态文本出现「已保存」且值持久化到注入的临时设置存储（若 `Settings` 无法注入路径，测试只验证内存状态 + 调用 save 的路径，按 T07A 提供的测试钩子实现；不得写真实 APPDATA）；校验失败（如非法历史条数）时错误就近显示、模态不关闭。
  - `settings_and_import_are_mutually_exclusive`：设置打开时点「导入旧版参数入口」→ 设置节点不可查、导入节点可查；Esc 关闭后回到无模态；不存在两个模态同时可见。
  - `legacy_import_preview_shows_diff_card_and_applies`：输入/注入合法 my.Config 路径并 `读取并预览` 后显示「已解析」与 `检测边长：旧版 0，已调整为上限 4000`；点 `应用到当前会话` 后模态关闭且当前 `OcrOptions` 被更新（通过 stub engine 或暴露给测试断言）；错误路径显示具体原因且应用按钮禁用/不生效。
  - 窄窗 `set_size(420,360)` 下模态宽度受限且表单行为上下布局（断言标签/控件 `rect()` 关系或宽度）。
  - 更新旧用例（`settings_and_import_paths_are_named_and_actions_scroll_into_view`、`settings_and_legacy_windows_show_only_their_own_status` 等）使之匹配模态，并保留「设置/导入状态不串」的验证目标。
- 命令：

```bash
cargo fmt --all -- --check
cargo test -p tianruo-desktop --locked
cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

- 至少 2 条关键用例反向验证（如去掉互斥判断后互斥用例变红、去掉校验分支后保存用例变红）。

## 7. 文档要求

- `panels/settings_modal.rs` / `legacy_modal.rs` 模块注释：模态宽度与响应式规则、草稿/保存/校验流程、`INTEGRATION(T03B/T04B)` 接线点、toast 采用哪种方式。
- `settings.rs` 若删除 `ui()`，在模块文档注明设置界面已迁移至 `panels/settings_modal.rs`。
- 不修改 README/HANDOFF；不新增零散文档。

## 8. 验收标准

- [ ] 设置与导入均为居中模态（`egui::Modal`），同一时刻最多一个；Esc/取消关闭、点遮罩不误关。
- [ ] 设置分组、字段帮助、需重启标记、脏数据提示、恢复默认/取消/保存、校验错误就地显示、保存成功提示全部可用。
- [ ] 导入支持路径输入 + 浏览 + 预览 + 对比卡（含 0→4000 文案）+ 应用当前会话；只读、不写源文件与设置。
- [ ] 现有设置/导入相关用例更新后全部通过且验证目标未削弱；`cargo test -p tianruo-desktop --locked`、`cargo test --workspace --locked`、clippy、fmt 全绿。
- [ ] 分支可基于 G2 单独编译与测试通过（不依赖 T03B 产物）；未越界修改 `state.rs`/`widgets/**`/`legacy_config.rs`。
- [ ] 至少 2 条关键用例反向验证；diff 未越过 §4；按七项格式汇报。

## 9. 输出与汇报格式

七项格式；「变更摘要」给出：`Layer` 在 `windows()` 的接线方式、给主代理合并 T03B 时的 2–3 条注意事项（哪行需要把工具栏按钮改调 `open_settings/open_import`）、输入框标签/无障碍名清单、保留文案清单；「未完成/风险」注明 Windows 下目录/文件对话框仅手工验证项。
