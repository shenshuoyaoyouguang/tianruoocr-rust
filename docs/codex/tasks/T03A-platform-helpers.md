# T03A · 平台交互辅助：原生文件/目录对话框、资源管理器定位与本地时间

| 字段 | 值 |
|---|---|
| 子任务 ID | T03A |
| 波次 / 可并行对象 | W2，可与 T02 / T04A / T06A / T07A 并行 |
| 分支 / worktree | `feat/t03a-platform-helpers`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P1 · M（1–1.5 人日） |
| 前置依赖 | 无（W0 基线）；T03B / T04B / T06B / T07B 都会调用本任务导出 |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T3（平台部分）、T6（本地时间）；契约 `CONTRACTS.md` §2.3 |

## 1. 角色与目标

你是本仓库的 Windows 平台工程师，只负责 **T03A：在 `crates/windows-platform` 增加可被桌面端复用的交互辅助函数**：
- `pick_image_file` / `pick_legacy_config_file` / `pick_directory` / `reveal_in_explorer`（原生 COM 对话框与资源管理器定位，不引入 `rfd` 或新 crate）；
- `local_now()` 与 `LocalDateTime`（历史时间显示用）；
- `FILE_DIALOG_SUPPORTED` 常量与跨平台桩实现。

**非目标**：不实现任何 UI 按钮/弹窗（T03B/T04B/T07B）；不修改 `selection.rs`、`window.rs`、捕获逻辑；不改 `apps/desktop/**`；不升级 `windows` crate 版本（只允许给已锁定的 `=0.62.2` 追加最小 feature）。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md` §1/§2.3/§4、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_REDESIGN_TASKS.md` T3/T6 中与文件选择、本地时间相关的条目；`UI_DESIGN.md` §5.2（导入/设置浏览流程）、§7.6 第 1 条（依赖决策：本仓库决定用原生 Win32，不引入 `rfd`）。
3. 代码：`crates/windows-platform/Cargo.toml`（`windows = "=0.62.2"`, features: `Win32_Graphics_Dwm`, `Win32_Graphics_Gdi`, `Win32_UI_HiDpi`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_WindowsAndMessaging`）、`crates/windows-platform/src/lib.rs`（模块声明、非 Windows 桩模式）、`crates/windows-platform/src/window.rs`（现有 Win32 调用风格）。
4. 测试资料：`crates/windows-platform/src/lib.rs:163-271` 的 `#[cfg(test)]` 纯逻辑测试风格（`cargo test -p tianruo-windows-platform --locked` 在非 Windows 也能跑纯逻辑部分）。

## 3. 职责边界

**必须做**
- 新增 `crates/windows-platform/src/dialog.rs` 与 `crates/windows-platform/src/clock.rs`，并按 `CONTRACTS.md` §2.3 导出。
- `Cargo.toml` 追加最小 feature（预计需要 `Win32_System_Com`、`Win32_UI_Shell`、`Win32_UI_Shell_Common`、`Win32_System_SystemInformation`；以实际编译所需为准，不多加无关 feature）。
- 跨平台桩：非 Windows 下 `pick_image_file`/`pick_directory`/`reveal_in_explorer` 返回 `Err(OcrError::Backend("…仅 Windows 支持…".into()))`；`local_now()` 返回 UTC 并可正确换算。
- 纯逻辑与测试：UTC 时间换算、输入校验（`reveal_in_explorer` 空/不存在路径快速失败）、`FILE_DIALOG_SUPPORTED`。

**不得做**
- 不改 `selection.rs`、`capture.rs`、`window.rs` 与 `lib.rs` 中 T08 将追加的导出之外的内容；不改 `apps/desktop/**`；不改 `Cargo.lock` 中的 crate 版本（除 feature 变更可能引起 lock 变动需在报告列出，若仅 feature 变化通常不改版本）。
- 不引入 `rfd`、`winapi`、`windows-sys` 等新依赖（`windows 0.62.2` 已足够）。
- 不把交互式对话框写成阻塞 UI 线程以外的怪状态（调用约定为主线程同步调用，返回 `Option<PathBuf>`）；不得在单元测试里真的弹出对话框。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `crates/windows-platform/src/dialog.rs`（新）、`crates/windows-platform/src/clock.rs`（新）、`crates/windows-platform/src/lib.rs`（仅追加 `#[cfg(windows)] mod dialog; mod clock;` 与导出 + 非 Windows 桩，不改既有项）、`crates/windows-platform/Cargo.toml`（仅 features 数组） |
| 允许写入（最小） | 无（`apps/desktop/**` 不改） |
| 只读 | `window.rs`、`selection.rs`、`apps/desktop/src/main.rs` |
| 禁止触碰 | `docs/`、`Cargo.lock` 中无关条目、其它任务拥有的文件 |

## 5. 实现要求

1. **对话框（Windows）**：用 `IFileOpenDialog`（`CoCreateInstance(FileOpenDialog)`）：
   - `CoInitializeEx(None, COINIT_APARTMENTTHREADED)`，`RPC_E_CHANGED_MODE`（已初始化）视为可用；返回 `S_FALSE` 也要配对 `CoUninitialize`（只在本次初始化成功时才 `CoUninitialize`）。
   - `pick_image_file`：`SetFileTypes` 过滤器 `PNG/JPEG (*.png;*.jpg;*.jpeg)`；`SetOptions(FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)`；`SetTitle("选择图片")`；`Show(owner_hwnd)`；取消（`ERROR_CANCELLED`）→ `Ok(None)`；成功用 `GetResult` + `GetDisplayName(SIGDN_FILESYSPATH)` → `Ok(Some(PathBuf))`。`owner: Option<isize>` 传入 HWND（`None` → 无 owner）。
   - `pick_legacy_config_file`：同流程，过滤器 `旧版参数 (*.Config;*.xml;*.config)`（`*.Config` 大小写不敏感匹配交给 Windows 过滤器处理），标题「选择旧版 my.Config」，成功返回选中文件路径。
   - `pick_directory`：同流程 + `FOS_PICKFOLDERS | FOS_PATHMUSTEXIST`，标题「选择模型目录」。
   - `reveal_in_explorer(path)`：路径必须存在否则 `Err(Backend)`；优先 `SHOpenFolderAndSelectItems`（需 `SHParseDisplayName` + `ILFindLastID`），实现成本高时允许 `explorer.exe /select,"<path>"`（正确引用路径，避免逗号/空格问题）——二选一并注释；返回 `Ok(())`。
   - COM 错误信息包含 HRESULT 十六进制便于排查。
2. **本地时间**：`LocalDateTime` 与 `local_now()`。Windows 调 `windows::Win32::System::SystemInformation::GetLocalTime`（补 `Win32_System_SystemInformation` feature 若编译需要）；非 Windows 用 `SystemTime::now()` 换算 UTC（纯函数 `unix_secs_to_datetime` 可单测，闰年/边界）。
3. **可测性**：把"选择结果到 `Option<PathBuf>` 的转换"中不依赖 COM 的部分（如 filter 构造、取消码判定、路径存在性校验）抽为纯函数并单测；COM 调用本身无法无头测试，写清手工步骤。

## 6. 测试要求与测试资料

- 单测（`dialog.rs` / `clock.rs` 内 `#[cfg(test)]`，在任意平台可跑）：
  - `FILE_DIALOG_SUPPORTED == cfg!(windows)`；非 Windows 下四个函数（`pick_*` ×3、`reveal_in_explorer`）返回 `Err` 且消息含「仅 Windows」。
  - `reveal_in_explorer`：不存在的路径返回 `Err`（不启动进程）；空路径返回 `Err`。
  - 时间换算：Unix 0 → 1970-01-01 00:00；闰年 2024-02-29；2027-01-01 12:34 示例（UTC 分支）；`LocalDateTime` 字段范围合法。
  - 取消码/过滤列表等纯函数断言（如实现）。
- 命令：

```bash
cargo fmt --all -- --check
cargo test -p tianruo-windows-platform --locked
cargo clippy -p tianruo-windows-platform --all-targets --locked -- -D warnings
cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked   # 有目标时；无则写明未运行
```

- 手工验收（Windows 实机，记录为「通过/未验证 + 步骤」）：点选 PNG/JPEG 返回路径；取消返回 `None` 不报错；目录选择；`reveal_in_explorer` 打开资源管理器并选中目标。

## 7. 文档要求

- `dialog.rs` / `clock.rs` 模块 rustdoc：平台差异、COM 线程模型、取消语义、feature 依赖说明。
- 不需要改 README/HANDOFF（如 windows feature 清单需要说明，写在模块 rustdoc 即可；集成阶段由主代理汇总）。
- 不新增零散 Markdown。

## 8. 验收标准

- [ ] `tianruo_windows_platform::{FILE_DIALOG_SUPPORTED, pick_image_file, pick_legacy_config_file, pick_directory, reveal_in_explorer, LocalDateTime, local_now}` 全部按契约签名导出。
- [ ] 非 Windows 桩与时间换算单测通过；`cargo test -p tianruo-windows-platform --locked`、clippy、fmt 通过。
- [ ] `cargo check -p tianruo-windows-platform --target x86_64-pc-windows-msvc --locked`（有工具链时）通过；无则如实标注并给出脚本/命令。
- [ ] 仅追加最小 feature，无新 crate；`Cargo.lock` 无非预期版本变化。
- [ ] 至少 1 条纯函数用例做过反向验证；diff 未越过 §4；七项格式汇报。

## 9. 输出与汇报格式

七项格式；「未完成/风险」必须包含 Windows 对话框手工验收步骤与是否已在本机执行；若 COM 实现有已知限制（如 owner HWND 生命周期）写清楚。
