# 天若 OCR 桌面端 UI 改版 v2.0 · 交付与评审记录

| 项目 | 内容 |
|---|---|
| 设计依据 | [`UI_REDESIGN_V2.md`](./UI_REDESIGN_V2.md)、[`redesign-v2-preview.html`](./redesign-v2-preview.html) |
| 交付分支 | `feat/ui-redesign-v2`（本地），目标远端 `origin/feat/ui-redesign-v2` |
| 同步基线 | `upstream/main` = `a62b2bd`（`v0.1.2`，已含 PR #4/#5/#6 与表格识别） |
| 验证环境 | Windows 10/11 · Rust 工具链 · 本机需设置 `RC_PATH` 指向 Windows SDK `rc.exe`（见 §5 环境说明） |

---

## 1. 上游同步记录

1. 同步前：本地 `main` 为 `39c43ba`（比 `origin/main` 领先 1 个提交、落后 `upstream/main` 13 个提交），工作区含未提交的图标/安装器/文档改动。
2. `git fetch upstream --prune && git fetch origin --prune` 后确认：工作区中的图标资源、`build.rs`、安装器与测试改动已由上游 PR #4（框选测试接入）与 PR #5（图标 + 安装器快捷键）合并；上游另新增 PR #6（v0.1.2）与表格识别模块（`crates/table-recognition`、`app/table.rs`、`panels/table_preview.rs`）。
3. 仅备份并保留本地独有的 `docs/ui-design/UI_REDESIGN_V2.md`、`docs/ui-design/redesign-v2-preview.html` 与调查记录，其余由上游版本取代。
4. `git reset --hard upstream/main && git clean -fd` 后恢复本地独有文档；`main` 现与 `upstream/main` 完全一致（`a62b2bd`）。
5. 从同步后的 `main` 切出 `feat/ui-redesign-v2` 承载本次变更，`main` 保持与上游一致。

> 上游新增的表格识别 UI 在首轮审计之后合入，尚未纳入本轮视觉/组件改造范围；其现状（内联原生控件、英文技术标签、硬编码颜色）列入 §6 后续项。

---

## 2. 本次落地范围与提交

本次为设计方案的**首批可交付切片**：P0 更新退出修复 + 设置草稿可信度 + 历史/查找关键路径 + 视觉令牌/焦点环基础；不包含完整操作栏状态化重构、矢量图标替换、设置双栏重排等后续阶段。

| 提交 | 内容 | 主要文件 |
|---|---|---|
| `a299d5f` | 视觉可访问性基础：`TEXT_TERTIARY #5F6F85`、`TEXT_DISABLED/BORDER_CONTROL #7C8BA1`、双环焦点、Switch 关轨/次按钮/输入边界统一 | `theme.rs`、`widgets/button.rs`、`widgets/form.rs`、`widgets/tests.rs` |
| `2d10924` | P0：更新安装交接前调用 `Shell::begin_exit()`，关闭请求不再被托盘改写为隐藏 | `shell.rs`、`app/update.rs` |
| `2fef20d` | 设置草稿保护（密钥计入脏状态、放弃确认、按字段生成保存提示、导入子层保留草稿并返回设置）、历史覆盖层防点击穿透与载入自动关闭、查找键盘闭环 | `main.rs`、`app/actions.rs`、`app/view.rs`、`editor.rs`、`panels/settings_modal.rs`、`tests.rs`、`ui_tests.rs` |
| `2aecb77` | 第一轮评审修复：Esc 层级优先级、载入后编辑器聚焦、干净状态回车不保存、显式禁用按钮不叠透明度、底栏单行/两行布局与高度预算、查找 `next` 语义拆分、校验失败去重、确认条焦点管理、更新退出可测化及测试补齐 | 上述文件 + `widgets/button.rs`、`widgets/mod.rs` |
| `92d4547` | 补 CPU 线程数修改的“重启后生效”保存提示测试 | `tests.rs` |
| `c4ab5f0` | 第二轮评审修复：确认条焦点改为显式单帧信号（避免编辑字段或重开设置时误抢焦点）、查找框 Enter 改到文本事件之后处理、查找焦点同帧输入测试、目录修改保存提示测试、导入应用轮询改 `pump_until`、退出判定收成 `Shell::close_is_hide` | `main.rs`、`app/actions.rs`、`app/view.rs`、`editor.rs`、`panels/settings_modal.rs`、`shell.rs`、`tests.rs` |
| `a622850` | 第三轮评审可选加固：查找框 `return_key(None)` 避免 Enter 先失焦再还焦导致的焦点环闪动与 IME 重置，仅在确实失焦时还焦 | `editor.rs` |

**推送结果**：`feat/ui-redesign-v2` 已推送至 `origin`（`shenshuoyaoyouguang/tianruoocr-rust`），PR 创建入口：<https://github.com/shenshuoyaoyouguang/tianruoocr-rust/pull/new/feat/ui-redesign-v2>。`main` 保持与 `upstream/main` 一致（`a62b2bd`）。

### 2.1 用户可见行为变化
| 场景 | 旧行为 | 新行为 |
|---|---|---|
| 设置未修改 | 保存按钮可点，提示“已保存，重启后生效” | 保存按钮禁用且保持清晰禁用配色；回车也不会绕过写盘 |
| 仅改输出/翻译 | 仍提示“重启后生效” | 提示“已保存，立即生效”；只有模型档位/目录/线程数显示“已保存，重启后生效” |
| 只改翻译密钥 | 底栏仍显示“设置已与保存值同步” | 视为未保存修改，保存按钮可用；取消需确认 |
| 脏设置点取消/×/Esc | 直接丢弃草稿 | 进入“放弃未保存的修改？”确认条；首次焦点落在“继续编辑”；Esc 退出确认并回到“取消”；再次取消才关闭 |
| 设置内打开旧版导入 | 重置草稿，关闭后回主界面 | 作为设置子层打开，草稿/错误保留；关闭或应用后回到设置 |
| 非宽屏历史覆盖抽屉载入 | 抽屉保持打开挡住结果 | 自动关闭并把焦点还给编辑器；宽屏仍并排并高亮当前项 |
| 查找栏 | `1 / N` 预显、0 匹配仍可点替换 | 未选中时显示“共 N 处”；0 匹配禁用查找下一处/替换/全部替换；查找框 Enter 下一处、Shift+Enter 上一处、Esc 关闭并聚焦编辑器；改词后首次 Enter 从第一处开始 |
| 焦点/边界 | 焦点环浅蓝 1.80:1、控件边框 1.48:1 | 焦点双环（2px 白间隙 + 2px `#1D4ED8`）、控件边界 `#7C8BA1`、辅助文字 `#5F6F85` |
| 更新安装 | 有托盘时关闭被拦截为隐藏，安装脚本等待进程退出 | 交接前置位退出状态，随后关闭请求直达进程退出（实机安装流程仍需人工验证） |

---

## 3. 多轮评审记录

评审采用三方并行：正确性（`review-correctness`）、UI/可访问性（`review-ui`）、测试与回归（`review-tests`）。每条发现均记录状态；修复后进入下一轮复审，直到三方通过。

### 3.1 第一轮（HEAD `2fef20d` 及工作区增量）

**结论：三方均为 CHANGES_REQUESTED（无 blocker；正确性 2 major / 2 minor，UI 4 major / 3 minor / 2 nit，测试 2 medium / 3 low）。**

| 编号 | 级别 | 发现摘要 | 处理 |
|---|---|---|---|
| R1-COR-01 / R1-UI-04 | major | 查找栏打开后再开设置/导入时，底层编辑器先消费 Esc，模态收不到；还焦到被遮住的编辑器 | **已修复**：`editor()` 仅在 `layer == None` 时处理查找 Esc/Enter；新增 `escape_goes_to_settings_modal_before_underlying_search_bar` |
| R1-COR-02 / R1-UI-03 | major | 非宽屏历史载入关闭抽屉后未把焦点还给编辑器 | **已修复**：新增 `focus_editor` 标记，载入后在下一帧请求编辑器焦点；`history_load_closes_overlay_on_non_wide_breakpoints` 增加焦点断言 |
| R1-COR-03 | minor | 干净状态下在模型目录/AppID 回车仍发出 Save 并写盘 | **已修复**：视图层 Save 前检查 `settings_dirty()`；新增 `clean_settings_enter_in_directory_does_not_save` |
| R1-COR-04 | minor | P0 更新退出缺少调用顺序回归测试 | **已修复**：抽出 `request_installer_exit`，`shell::should_hide_on_close` 纯函数；新增 `installer_exit_sets_shell_exit_before_requesting_close` 与 `begin_exit_prevents_tray_from_treating_close_as_hide` 扩展断言 |
| R1-UI-01 | major | 「保存设置」被 `add_enabled_ui` 再乘 `disabled_alpha=0.5`，干净态按钮文字约 1.7:1、几乎不可见 | **已修复**：新增 `primary_button_enabled` 显式控制可用态，不叠加透明度；禁用仍保持 `WidgetInfo(enabled=false)`、不可点击与完整禁用配色；设置底栏改用该入口 |
| R1-UI-02 | major | 420×360 下底栏被右对齐布局撑高，按钮越出视口、正文被压扁 | **已修复**：`footer` 行高固定，桌面单行、紧凑两行；紧凑高度预算由 176 调为 203；新增 `settings_discard_confirmation_fits_minimum_window` 与模态外框都在视口内的断言；失败底栏文案缩短为“保存失败，详情见正文” |
| R1-UI-05 | minor | 改查询词后旧选区仍作起点，首次 Enter 可能落到第二处 | **已修复**：拆分 `Search::next`（替换/光标推进沿用）与 `next_after_match`（查找框从第一处重查）；新增单元测试覆盖旧选区、反向回绕 |
| R1-UI-06 | minor | 校验失败在正文顶部与底栏重复提示且措辞不一；未实现滚动到首错 | **部分修复**：校验失败不再写 `settings_status`，只在字段与底栏显示统一文案；滚动到首个错误字段留作后续（见 §6） |
| R1-UI-07 | minor | 确认条出现时无默认焦点，Esc 退出确认后焦点悬空 | **已修复**：首次显示确认条聚焦“继续编辑”；退出确认后首帧把焦点交给“取消”；测试断言两处焦点 |
| R1-UI-08 / R1-UI-09 | nit | 文案与设计稿不完全一致；确认条显示期间仍可编辑正文 | **保留并记录**：沿用既有用户可见文案“已载入编辑”“已保存，重启后生效”，避免无谓破坏既有契约；确认条期间继续编辑会收起确认并保持未保存状态，已有测试覆盖，视为可接受行为 |
| R1-TEST-01 | medium | 退出标志测试仅断言布尔值，未验证关闭请求不被拦截 | **已修复**：`should_hide_on_close` + route + 退出请求测试，见 R1-COR-04 |
| R1-TEST-02 | medium | Settings→Import→Apply 分支无用例，独立导入与设置内导入语义分叉 | **已修复**：`import_from_settings_applies_and_returns_to_settings_with_draft` 验证应用后回设置、草稿保留、引擎参数更新、Toast |
| R1-TEST-03 | low | 0 匹配时未断言“查找下一处”禁用 | **已修复**：在 `find_bar_shows_count_and_not_found_without_losing_focus` 补充断言 |
| R1-TEST-04 | low | 确认条出现后再编辑应收起确认，无测试 | **已修复**：在 `settings_discard_confirmation_fits_minimum_window` 中追加断言 |
| R1-TEST-05 | low | CPU 线程/目录/模型的“重启后生效”覆盖不均 | **已修复**：新增 `cpu_thread_change_uses_restart_save_message`；目录路径已由 `settings_keyboard_stays_in_modal_and_directory_enter_saves` 覆盖 |

> 未列入本次范围但由评审指出的后续项统一记录在 §6，不在第一轮中按缺陷处理。

### 3.2 第二轮（HEAD `92d4547`）

**结论：三方均为 PASS（无 blocker/major；正确性 2 minor，UI 2 minor + 1 nit，测试 4 minor）。** 所有 R1 项经复核确认已修复或按约定保留；第二轮 minor 在 `c4ab5f0` 中处理。

| 编号 | 级别 | 发现摘要 | 处理 |
|---|---|---|---|
| R2-COR-01 / R2-UI-01 | minor | 确认条焦点用持久化 id 翻转检测：确认条期间编辑字段收起确认时会误把焦点从正在编辑的控件抢到“取消”；“放弃修改”关闭后标志残留，下次打开设置首帧焦点落在“取消” | **已修复**：改为显式单帧信号 `settings_confirm_focus` / `settings_refocus_cancel`，经 `SettingsModalMeta` 传入，仅“进入确认条”与“取消/Esc/继续编辑退出确认条”置位，渲染后清零并在打开/关闭/保存/重置路径复位；测试断言编辑字段后“取消”不聚焦、放弃后重开无残留焦点 |
| R2-COR-02 | minor | 查找框 Enter 在 TextEdit 应用本帧文本/粘贴事件之前处理：同帧“输入 + Enter”会用旧查询词跳转或留下旧词选区 | **已修复**：Enter 移到 TextEdit 与 `search.reset()` 之后处理，失焦后 `request_focus` 还焦查找框；新增 `search_enter_applies_same_frame_text_before_jumping` |
| R2-UI-02 | minor | 其他调用点（查找栏、清除密钥、操作栏等）仍用 `add_enabled_ui` 叠加 `disabled_alpha=0.5`，禁用文字对比度约 1.7:1 | **记录为后续**：属既有实现遗留，非本次回归；本次已保证设置保存按钮与设计令牌达到 ≥3:1，统一改造列入 §6 |
| R2-UI-03 | nit | segmented 选项间距 2px，焦点双环（外扩 5px）会被相邻选项填充遮住一侧边 | **记录为后续**：见 §6，当前不影响操作与可辨识性 |
| R2-TEST-01 | minor | 设置内导入应用用例用固定 200 次循环轮询后台读取，无墙钟超时 | **已修复**：改用 `pump_until(..., Duration::from_secs(5), ...)` |
| R2-TEST-02 | minor | `settings_restart_required` 的 directory 分支无独立用例 | **已修复**：新增 `directory_change_uses_restart_save_message` |
| R2-TEST-03 | minor | 托盘钩子的唯一调用点未覆盖 | **部分处理**：退出判定收成 `Shell::close_is_hide` 并在轮询调用、单测断言；真实托盘存在时的关闭拦截仍依赖实机验收（见 §5） |
| R2-TEST-04 | minor | 确认条继续编辑只断言确认条消失，未断言草稿保留与焦点 | **已修复**：断言 `settings_draft.model == ModelSize::Tiny` 且“取消”不聚焦 |

### 3.3 第三轮（HEAD `c4ab5f0`）

**结论：三方均为 PASS（无 blocker/major）；R2-COR-01/UI2-01、R2-COR-02 确认已修复，T1–T4 确认已落实且断言有效。**

| 编号 | 级别 | 发现摘要 | 处理 |
|---|---|---|---|
| R3-C4-01 / R3-UI-01 | 低/建议 | 查找框 Enter 仍会先触发单行 TextEdit 失焦再由 `request_focus` 恢复，可能丢一帧焦点环并触发 IME interrupt | **已加固（`a622850`）**：查找框加 `return_key(None)`，Enter 统一由后续 `consume_key` 处理；仅在 `!query.has_focus()` 时还焦 |
| R3-T1 | 观察 | `shell.close_is_hide` 单测在无托盘实例上恒为 false，无法发现漏传 `exiting` | **记录**：真实托盘+退出判定由 `should_hide_on_close(true, exiting, true)` 断言覆盖，真实托盘拦截依赖实机验收（§5） |
| R3-T2 | 观察 | 另两处旧版导入用例仍使用无墙钟上限的 200 次轮询 | **记录为后续**：非本次改动引入，与 T1 一并列入 §6 清理项 |

`a622850` 为第三轮后的 3 行可选加固，已单独复审确认（见 §3.4）。

### 3.4 加固提交复审（HEAD `a622850`）

**结论：PASS（仅指出 1 处注释与实现不符，随文档提交一并改正，无逻辑改动）。** 确认 `return_key(None)` 后 Enter/Shift+Enter 仍由后续 `consume_key` 按“先 Shift 后无修饰”顺序消费；TextEdit 不消费输入事件，Enter 不会被二次处理；`!query.has_focus()` 不会误跳过还焦；IME、Esc、鼠标按钮路径无回归；测试 248 passed / 0 failed / 2 ignored。

---

## 4. 验证记录

| 检查 | 命令 | 结果 |
|---|---|---|
| 格式 | `cargo fmt --all -- --check` | 通过 |
| Lint | `cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings` | 通过（0 告警） |
| 桌面端测试 | `cargo test -p tianruo-desktop --locked --no-fail-fast` | 248 passed / 0 failed / 2 ignored（2 个 ignored 需官方模型，与本改动无关） |
| 工作区测试 | `cargo test --workspace --locked --no-fail-fast` | 桌面端 246（`c4ab5f0` 前）及多数 crate 通过；`tianruo-onnx`（6 过 3 败）、`tianruo-paddle-ocr`（26 过 2 败）失败：本机 `onnxruntime.dll` 为 1.17.1，而 `ort 2.0.0-rc.15` 要求 ≥1.31.x（环境依赖，非本次改动） |
| 实机/视觉 | — | 尚未运行真实桌面会话与读屏；需按 §6 手工验证更新安装、字体、Esc/焦点与 100%/125%/150% 缩放 |

### 环境说明

本机沙箱禁止 `reg.exe`，`winresource` 无法自动定位 Windows SDK，直接构建会选到相对路径 `bin\x64\rc.exe` 并失败。验证时显式设置：

```powershell
$env:RC_PATH = "$env:ProgramFiles(x86)\Windows Kits\10\bin\10.0.26100.0\x64\rc.exe"
```

该设置只影响本机构建环境，未修改仓库构建脚本；CI 环境按其原有 Windows SDK 配置运行。

---

## 5. 风险与待人工验证

1. **更新安装退出**：代码路径与测试已证明 `exiting` 置位先于 `Close`，但真实安装器握手、托盘存在/不存在、`apply-update.ps1` 等待退出仍需实机确认。
2. **模态与焦点**：确认条首帧聚焦/退出聚焦、Esc 层级、历史覆盖层首帧防穿透均已由 `egui_kittest` 覆盖；真实 Windows 字体、Narrator 播报与鼠标→键盘切换仍需手工验收。
3. **最小窗口字体宽度**：kittest 缺字回退会低估真实中文字宽；420×360 底栏单行/两行切换与失败文案宽度应在真实微软雅黑 UI 下复核。
4. **表格识别 UI**：上游新增功能未纳入本次视觉改造，仍含硬编码颜色、英文标签与内联控件。

---

## 6. 后续 backlog（本次未实现）

- 状态化 ActionBar 与单主按钮：空状态双「截图识别」、对照态复制语义冲突、历史/设置移入头部。
- 矢量图标集与品牌母题统一（替换 `◷ ⚙ ▧ ×` 等字形图标）。
- 设置 640 双栏五分区 + 分区深链（历史「调整条数」/翻译未配置/模型失败直达）、翻译字段条件显示、校验失败滚动到首错并聚焦。
- 历史覆盖层完整模态化：遮罩、焦点圈闭、关闭键入头、条目无障碍名称带序号；宽屏/窄屏抽屉布局重排。
- 更新状态卡、安装前二次确认、头部更新徽标；旧版导入状态清理与自动读取。
- 表格识别 UI 重设计（中文标签、令牌化配色、预览布局）。
- 查找栏 Ctrl+F / Ctrl+, / Ctrl+H、上一处/关闭按钮与两行窄屏布局。
- 统一消除 `add_enabled_ui` 对按钮的二次透明度叠加（查找栏、设置“清除密钥”、操作栏禁用项等），补禁用态 ≥3:1 对比度测试；segmented 相邻选项焦点环改为统一后绘或加宽间距。
- 清理旧版导入用例剩余的 200 帧无墙钟上限轮询，统一改用 `pump_until`。
- 深色主题（不在 v2.0 范围）。

---

*本内容由 AI 生成，请核实后使用。*
