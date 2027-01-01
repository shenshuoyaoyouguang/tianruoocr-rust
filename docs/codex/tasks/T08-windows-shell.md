# T08 · Windows 平台外壳重绘：全屏框选浮层与托盘

| 字段 | 值 |
|---|---|
| 子任务 ID | T08 |
| 波次 / 可并行对象 | W1，可与 T01 / T05 / T10 并行 |
| 分支 / worktree | `feat/t08-windows-shell`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P1 · L（2–2.5 人日，含 Windows 实机走查时间另计） |
| 前置依赖 | 无（W0 基线） |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T8；规范 `UI_DESIGN.md` §5.3、§7.5 阶段 4/5；`HANDOFF.md` #24 |

## 1. 角色与目标

你是本仓库的 Windows 平台工程师，只负责 **T08：重绘全屏框选浮层并升级托盘图标与菜单**。
交付后：框选时选区外 55% 压暗、2px 品牌描边（#2563EB）、实时尺寸标签（物理像素按锚点屏 DPI 换算为逻辑尺寸）、顶部操作提示条；托盘使用 16/20/24/32/48 多尺寸图标、菜单含标题行与「截图识别」项（带快捷键/不可用标注）、显隐互斥文案、tooltip 随状态更新；纯逻辑部分在任意平台可无头单测。

**非目标**：不改桌面主窗口/模态/组件（T02/T03B/T07B）；不新增 crate 依赖；不改 `capture.rs` 的裁剪/返回 `ImageInput` 语义；不实现点击穿透或放大镜（未在方案内）；不修改 `tools/smoke/desktop-smoke.ps1` 的既有断言（除非提示条导致等待条件变化，须保持等价覆盖并在报告说明）。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md` §1/§2.3/§4、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_DESIGN.md` §5.3、§7.5（阶段 4/5）；`docs/ui-design/preview.html` H/I 段（可选）。
3. 代码：
   - `crates/windows-platform/src/selection.rs:29-249`（`window_proc`、`select_screen_region`、`paint_selection`、`WM_PAINT`）
   - `crates/windows-platform/src/window.rs`（DPI awareness、`wait_hidden_frame`）、`lib.rs:1-63,131-161`（导出与 `crop_region`）
   - `crates/windows-platform/Cargo.toml`（`windows = "=0.62.2"` 已启用 Gdi/Dwm/HiDpi/Input_KeyboardAndMouse/WindowsAndMessaging）
   - `apps/desktop/src/shell.rs`（1–233 行全部，重点 29–44 `route`、72–87 `tray()`、111–135 `capture_label`/`enable_hotkey`、138–179 `poll_shell`）
   - `apps/desktop/src/capture.rs`（框选启动/取消/恢复窗口）
4. 测试资料：`crates/windows-platform/src/lib.rs:163-271` 现有几何单测；`shell.rs:195-233` 现有热键/路由测试；`HANDOFF.md` #24 混合 DPI 验收表；`tools/smoke/desktop-smoke.ps1` 框选步骤。

## 3. 职责边界

**必须做**
- 浮层绘制：压暗、描边、尺寸标签、提示条；GDI 资源缓存与释放。
- DPI 纯函数 `logical_size` 与标签位置 `label_placement`（任意平台单测）。
- 托盘多尺寸图标资产、图标选择/更新、菜单模型纯函数、菜单重建时机、`set_status`。
- 文档：`HANDOFF.md` #24 实机结果（若无法实机则写明未验证）、`shell.rs`/selection 公共说明。

**不得做**
- 不碰 `apps/desktop/src/main.rs`（`set_status` 由 T04B 以后调用）；不改 `crates/windows-platform/src/dialog.rs`、`clock.rs`（T03A 的）；不改 `Cargo.toml` 版本；不新增 `rfd` 等依赖。
- 压暗不得改变裁剪输入：裁剪仍从**未压暗**的内存位图取像素再送回 OCR，不得从压暗后的屏幕重新 `BitBlt`。
- 不把 `cargo check` 当成 Windows 实机通过；实机走查由你尽力执行（若本机有桌面会话），否则逐项列为「未验证」并给出精确步骤。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `crates/windows-platform/src/selection.rs`、`crates/windows-platform/src/window.rs`、`crates/windows-platform/src/geometry.rs`（新增，如需纯函数）、`crates/windows-platform/src/lib.rs`（仅追加你的导出，不动 T03A 的 `mod dialog/clock` 行）、`apps/desktop/src/shell.rs`、`apps/desktop/assets/tray/**`（新增）、`apps/desktop/tray.png`（替换或保留给 T08 决定；如需删除须同步 `shell.rs`） |
| 允许写入（最小接线） | 无 `main.rs` 修改 |
| 只读 | `apps/desktop/src/capture.rs`、`main.rs`、`crates/windows-platform/Cargo.toml` |
| 禁止触碰 | `docs/codex/`、`docs/ui-design/`、其它任务拥有的文件、`Cargo.toml`/`Cargo.lock` |

> 与 T03A 的 `lib.rs` 邻接：T03A 在 W2 才改 `lib.rs` 追加 `dialog/clock` 导出；你只追加自己的 `mod geometry; pub use ...` 行，保持 diff 最小，合并由主代理处理。

## 5. 实现要求

1. **浮层（`selection.rs`）**
   - `WM_PAINT`：先拷贝背景位图，再用 `AlphaBlend`（`SourceConstantAlpha = 140`，`AC_SRC_OVER`）把选区外四块矩形压暗；选区边框用 2px 实心 pen（`#2563EB`）空心矩形（或等价双像素 `FrameRect`，保持 2px 视觉与对齐裁剪边界）；标签与提示条用 `CreateFontW`/`DrawTextW` 绘制到窗口表面（注意 `SetBkMode(TRANSPARENT)` 与背景小底板）。
   - 尺寸标签文本由 `logical_size(physical_w, physical_h, dpi)` 得出（无单位后缀，格式 `{w} × {h}`，与设计稿「380 × 92 px」一致可带 `px`，实现内统一并在测试与注释写明）；位置按 `label_placement(selection, cursor, screen) ` 自动翻转/钳制。
   - 提示条顶部居中：文案包含「拖动鼠标框选要识别的文字」「松开识别」「Esc」「右键」「取消」关键词（与设计稿一致，可用中圆点分隔）。
   - pen/brush/font 缓存在窗口状态中（只在初始化或 DPI 变化时重建），窗口销毁/退出时释放；禁止每次 `WM_MOUSEMOVE` 新建 GDI 对象。
   - `WM_DPICHANGED` / 光标跨屏时若锚点屏 DPI 变化，重建字体并更新尺寸标签；DPI 通过 `MonitorFromPoint(MONITOR_DEFAULTTONEAREST)` + `GetDpiForMonitor(MDT_EFFECTIVE_DPI)` 获取（`windows` 的 HiDpi feature 已启用）。
   - 保持 Esc/右键取消、`<4×4` 视为取消（若现有尚未实现则按 `UI_DESIGN.md` §7.5 阶段 4 补上）、松开后返回 `ImageInput` 的全部现有行为。
2. **托盘（`shell.rs` + 资产）**
   - 重绘图标（主色 #2563EB，风格与 `UI_DESIGN.md` 托盘规格一致），至少产出 16/20/24/32/48 五个尺寸 PNG（内嵌 `include_bytes!`，不运行时读文件），旧 `tray.png` 视情况保留作 32 或删除。
   - `tray()` 按当前系统/窗口 DPI 选择最接近尺寸图标；提供在 DPI/托盘重建（`TaskbarCreated`）后重新设置图标；使用 `tray-icon 0.29` 已有 API（`set_icon`、`Icon::from_rgba`；如需 `.ico` 路径则不得新增 crate feature，可保持 PNG 内嵌方案）。
   - 菜单模型纯函数（契约 §2.3）：标题行「天若 OCR · 就绪/识别中…/模型未加载」（disabled 项）、「截图识别（Ctrl+Shift+F4）」或热键不可用时「截图识别（快捷键不可用）」仍可点击、「显示主窗口」与「隐藏到托盘」按可见性互斥显示、「退出」。`enable_hotkey()` 成功后重建菜单；`poll_shell` 处理显隐/托盘事件后刷新菜单；tooltip 带状态词。
   - `pub fn set_status(&mut self, status: &str)`：更新标题行与 tooltip，并触发菜单重建；非 Windows 编译为空实现。双击仍触发截图识别（现有 `TrayIconEvent::DoubleClick` 行为保留）。
   - `capture_label()` 输出保持 `截图识别 (Ctrl+Shift+F4)`（无热键时 `截图识别`），与桌面 CTA 文案兼容测试共用语义（见 `CONTRACTS.md` §3）。
3. **纯函数与测试可见性**：几何/标签/菜单模型放在不依赖 HWND 的位置，`#[cfg(test)]` 或公开纯函数均可；`route` 保持可测。

## 6. 测试要求与测试资料

- 任意平台可跑（`cargo test -p tianruo-windows-platform -p tianruo-desktop --locked`）：
  - `logical_size(570,138,144) == (380,92)`；`(96,96,96) == (96,96)`；`(1,1,144)` 取整规则；0 尺寸下限 1。
  - `label_placement`：默认右下、贴近右边界翻转、贴近下边界翻转、屏幕越界钳制。
  - 菜单模型：状态/热键可用性/可见性组合下的条目集合与文案（至少 4 组）；`route` 现有测试（`shell.rs:195-233`）保持通过。
  - 若把压暗/边框绘制抽成接受 `&mut [u8]` 的纯函数（可选），补像素级单测；否则在报告中写清须实机验证。
- 编译级：`cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked`（本机有目标时）；`cargo build --workspace --release --locked`（Windows 本机）。
- Windows 实机走查（按 `HANDOFF.md` #24 表格，记录构建版本/分辨率/缩放/排列/结果/失败截图；无法执行则逐项标「未验证」）：
  - 单屏 100% / 150%：正向、反向拖框；选区外压暗、2px 描边对齐裁剪边界、尺寸标签数值换算正确、提示条不遮挡选区且不影响鼠标；Esc/右键取消；`<4×4` 取消。
  - 主屏 100% + 副屏 150%（副屏在左/上，负坐标）；双屏 125%/200% 双向跨屏拖框；标签随锚点屏 DPI 变化。
  - 托盘：100%/150%/200% 下图标清晰、菜单标题/快捷键项/显隐互斥/tooltip 状态词/双击截图/退出；`tools/smoke/desktop-smoke.ps1` 框选与 Esc 步骤仍通过（如改动脚本须保持等价检查并说明）。
- GDI 资源：代码审查确认 pen/brush/font 缓存复用、销毁时释放；可选在连续拖动后用任务管理器/Process Explorer 观察句柄稳定（记录结果）。

```bash
cargo fmt --all -- --check
cargo test -p tianruo-windows-platform -p tianruo-desktop --locked
cargo clippy -p tianruo-windows-platform -p tianruo-desktop --all-targets --locked -- -D warnings
```

## 7. 文档要求

- `HANDOFF.md`：在「Windows 混合 DPI 框选（#24）」或新增小节记录本次实机走查结果（未执行则写「未在实机验证」+ 步骤）；更新托盘相关说明（多尺寸图标来源、菜单项、双击行为）。
- `selection.rs` / `shell.rs` 模块注释说明绘制层级、资源生命周期、菜单模型。
- 不写额外零散文档；资产文件放 `apps/desktop/assets/tray/`（新增目录允许）。

## 8. 验收标准

- [ ] 纯函数单测全部通过（尺寸换算、标签位置、菜单模型），现有几何/`route`/热键测试全绿。
- [ ] `cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked` 与（Windows 上）release 构建通过。
- [ ] 压暗、2px 描边、尺寸标签、提示条均已实现且不改变裁剪来源像素；GDI 对象按窗口生命周期缓存释放。
- [ ] 托盘多尺寸图标、标题行、截图识别项（含快捷键/不可用）、显隐互斥、tooltip、双击、退出已接入；`set_status` 可从外部更新。
- [ ] 实机走查表逐项给出「通过/失败/未验证」及证据；`desktop-smoke.ps1` 既有步骤不被削弱。
- [ ] 至少 1 条关键纯函数用例做过反向验证；diff 未越过 §4；提交前通过 Gate S，按七项格式汇报。

## 9. 输出与汇报格式

七项格式：分支与提交 / 变更摘要 / 文件清单（含新增图标资产与尺寸）/ 命令结果（区分「已运行通过」与「未运行/未验证」）/ 覆盖矩阵 / 未完成与风险（明确列出本机无法验证的 Windows 交互与实机步骤）/ `CONTRACT_CHANGE_REQUEST`。
