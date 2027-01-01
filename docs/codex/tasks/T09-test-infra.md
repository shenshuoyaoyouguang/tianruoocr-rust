# T09 · UI 回归测试基建、交叉用例补充与文档收口

| 字段 | 值 |
|---|---|
| 子任务 ID | T09 |
| 波次 / 可并行对象 | W5（最终波次，G4 之后串行单人收口） |
| 分支 / worktree | `feat/t09-tests`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P1 · M（1.5–2 人日） |
| 前置依赖 | G4：T01–T08、T10 全部合入（含 T03B 布局、T04B 反馈、T06B 历史、T07B 模态） |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T9；规范 `UI_DESIGN.md` §7.4/§7.5；`README.md` Testing 小节 |

## 1. 角色与目标

你是本仓库的测试工程师 + 集成审校，只负责 **T09：抽取桌面测试公共支撑、补齐跨任务 UI 回归用例、核对契约一致性/覆盖率/可运行性，并更新测试文档**。
交付后：测试 helper 从 `main.rs` 的巨型测试段抽到 `test_support.rs` 且原有用例语义不变；新增交叉用例覆盖各任务单测覆盖不到的组合行为；最终 Gate G5 的「一致性 / 覆盖率 / 可运行性」检查有据可查。

**非目标**：不修功能实现（如发现功能缺陷，记录在报告中并给出复现；除非是测试抽取本身的机械修复）；不重写业务逻辑；不新增产品功能；不引入 `wgpu`/`snapshot` 等新依赖 feature（除非你评估后确认不引入 `Cargo.lock` 版本变化且确有价值——默认不做，只在报告中给评估结论）；不修改 `docs/ui-design/`、`docs/codex/`。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md`（§1–§4）、`docs/codex/MERGE_GATE.md`（重点 §1 与 §2 G5）。
2. `docs/ui-design/UI_DESIGN.md` §7.4（文案/无障碍）、§7.5（分阶段验收）。
3. 代码（G4 后最新状态）：`apps/desktop/src/main.rs` 测试段（约 560–1455 行，含 `harness_for`/`stub_engine`/`drop_file`/`pump_until`/`copied_text`/`click_and_collect_copy`/`await_*`）、`apps/desktop/src/{theme.rs, state.rs, history.rs, editor.rs, settings.rs, legacy_config.rs, shell.rs, capture.rs}` 的测试、`apps/desktop/src/widgets/**`、`apps/desktop/src/panels/**`、`README.md` Testing 小节、`HANDOFF.md` 待补验证。
4. 测试资料：全仓测试清单（用 `grep -rn "#\[test\]" crates apps` 统计），`apps/desktop/tests/fixtures/ocr_sample.png`；ignored 模型测试的环境变量与命令（见 `README.md`）。

## 3. 职责边界

**必须做**
- 新增 `apps/desktop/src/test_support.rs`（`#[cfg(test)]`，在 `main.rs` 加 `#[cfg(test)] mod test_support;`）：
  - 迁移 `harness_for`、`stub_engine`、`text_result`、`result_with_text`、`drop_file`、`pump_until`、`copied_text`、`click_and_collect_copy`、`await_engine`/`await_decode`/`await_ocr`（以及此过程中新增的 stub/helper，如可取消 stub）。
  - 迁移后 `main.rs` 测试段改为 `use crate::test_support::*;`，**不得改变任何既有断言的强度与语义**；仅允许因模块路径需要的可见性（`pub(crate)`）调整。
- 新增/补齐跨任务组合用例（优先放在 `main.rs` 测试段或新增 `#[cfg(test)] mod ui_tests;`，按仓库结构选；至少覆盖下列场景，已存在同语义用例可改名复用但不得重复造轮子）：
  1. 主题与启动：`apply` 后 `Visuals` 浅色/关键令牌生效（若 T01 已测，可省略重复）。
  2. 三档断点与空状态（720/600/420）：操作栏可见项、空状态按钮、抽屉/模态的开合；已有 T03B/T06B 用例则核对并补缺口（如 600 宽下打开抽屉不压扁编辑区、420 下打开模态宽度受限）。
  3. 拖拽悬停高亮 → 松开落点触发一次 OCR 的端到端（含 `hovered_files` 路径）。
  4. 识别闭环：拖入 → 识别中保留旧文本（可见文本未清空）→ 成功 → 标题 `${N} 字 · ${M} 行` 与耗时展示 → 历史新增一条 → 复制全部出现「已复制 N 个字符」toast → Toast 纯函数/时钟过期后不再显示。
  5. 取消识别：在跑任务点取消 → 状态回就绪、文本保留、历史不新增、迟到结果不覆盖；随后新任务成功。
  6. 失败路径：空结果（非危险色/非「识别失败」）、后端失败（保留文本 + Alert）、模型缺失（列出路径 + 重试加载 + 检查模型目录动作可查）至少各 1 条端到端或组件级用例。
  7. 设置与导入：设置模态脏数据/取消/保存/校验失败；导入预览对比卡（含 `检测边长：旧版 0，已调整为上限 4000`）与互斥；两者与历史抽屉互斥（同刻只一个次级层）。
  8. 历史：载入编辑清 pending；清空回执；上限裁剪。
  9. 无障碍扫描：遍历当前界面主要纯图标/图标按钮，断言 AccessKit 名称非空（可通过 kittest 遍历或逐个 `get_by_label` 验证既有名称：`历史`、`设置`、`关闭`、`更多操作` 等；用列表驱动断言）。
  10. 文案契约：以 `CONTRACTS.md` §3 表为清单，逐项 grep/断言仍存在（`截图识别`、`复制全部`、`合并复制`、`合并断行`、`查找替换`、`历史`、`设置`、`重试加载模型`、`清空历史`、`复制`、`查找下一处`、`替换`、`全部替换`、`保存设置`、`恢复默认`、`读取并预览`、`应用到当前会话`、`未找到`、DPI 警告文案等）。
- **一致性审校**（不修实现，只出报告）：核对每个已完成任务的覆盖矩阵是否都有对应测试名；对全仓做以下 grep 并汇总结果给主代理：
  - `Color32::from_rgb(` / `from_rgba_unmultiplied(` 在 `apps/desktop/src`（除 `theme.rs` 与测试）命中数；
  - `copy_text(` 调用点是否只剩统一入口（`Desktop::copy_with_toast`）；
  - `record_history(` 定义/调用点唯一性；
  - `OcrResult {` 构造点全部带 `metrics`；
  - `show_settings`/`show_legacy_import` 等旧布尔字段是否已清除；旧浮动 `egui::Window`（设置/导入/历史）是否已移除；
  - `#\[ignore\]` 是否新增（应仅原有模型/实机用例）。
- **文档收口**：
  - `README.md` Testing 小节更新：测试总数/结构（`test_support.rs`）、如何跑 UI 测试、可选快照评估结论（若无）、ignored 模型测试命令保持可用。
  - `HANDOFF.md`：「待补验证」中更新本轮需 Windows 实机确认的清单（框选混合 DPI、托盘多尺寸/菜单、对话框、IME、关窗到托盘、混合 DPI 表格 #24 结果空缺）、状态描述与当前实现一致（如历史抽屉/模态/主题/WM 小幅更新）。
  - 在报告给出文档 diff 摘要。

**不得做**
- 不修改生产代码语义（`theme`/`widgets`/`panels`/`core`/`paddle-ocr`/`onnx`/`windows-platform`/`shell.rs` 等）——发现缺陷只报告并给复现（如为测试可测性必须加 `#[cfg(test)]` 可见性/注入点，须限制在最小范围并在报告列出）。
- 不删除/放宽既有断言；不新增 `#[ignore]`；不引入新依赖或 `Cargo.toml`/`Cargo.lock` 变更；不改 `docs/ui-design/`、`docs/codex/`。
- 不把 1.8s 真实等待、真实弹窗、真实网络/模型调用写进默认测试。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `apps/desktop/src/test_support.rs`（新）；`apps/desktop/src/main.rs` 的 `#[cfg(test)] mod tests`（抽取引用 + 新增交叉用例 + 必要的 `#[cfg(test)] mod test_support;` 声明）；如需可在 `apps/desktop/src/` 下新增 `#[cfg(test)]` 测试模块文件（须在 `main.rs` 声明） |
| 允许写入（文档） | `README.md`、`HANDOFF.md`（仅测试/验证状态相关段落） |
| 只读 | 其余所有源码 |
| 禁止触碰 | `docs/ui-design/`、`docs/codex/`、`Cargo.toml`/`Cargo.lock`、生产代码文件 |

## 5. 实现要求

1. `test_support.rs` 中的 helper 尽量保持原函数签名/行为，迁移后 `main.rs` 测试段只做 `use crate::test_support::*;` 与可见性适配；`stub_engine` 若需支持取消/进度（T05/T04B 已扩展），按其最终签名同步。
2. 新增用例不重复已有用例语义：先 `grep -n "fn .*(" main.rs` 盘点现有测试名，再决定新增/改造；报告中给出「盘点到的新增缺口 → 测试名」映射。
3. 每条新用例做反向验证（至少 3 条最关键用例）：临时破坏对应实现/断言条件确认变红后恢复，报告写明命令与结果。
4. 测试总耗时控制：单用例 < 2s（模型 ignored 不计）；不使用固定长 sleep（沿用 `pump_until` 轮询思路）。
5. 文案/无障碍扫描用数据驱动（`[&str]` 列表循环断言或 `grep` 脚本化），便于后续维护。
6. 快照评估（可选，仅给结论）：是否值得启用 `egui_kittest` 的 `snapshot` feature（注意会引入 `wgpu` 依赖栈与 `Cargo.lock` 变化，当前任务禁止改 lock → 默认结论为「不启用，继续纯语义断言；原因写入 README/报告」）。

## 6. 测试要求与测试资料

- 执行：

```bash
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --release --locked
cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked   # 有工具链时；否则报告注明
git diff --stat main...HEAD
```

- 若环境具备模型与 ORT DLL，额外运行并记录结果；否则在报告中逐条写「未运行：原因」：
  - `cargo test -p tianruo-paddle-ocr --test official --locked -- --ignored`（`TIANRUO_PADDLE_MODELS`、`TIANRUO_OCR_MODEL=small`、`TIANRUO_OCR_FIXTURE`）
  - `cargo test -p tianruo-desktop recognize_dropped_fixture --locked -- --ignored`
- 统计并报告：workspace 测试总数（迁移前基线 → 最终）、桌面测试数、各任务新增测试汇总、ignored 列表未变（除原有）。

## 7. 文档要求

- `README.md` Testing 小节：更新测试清单/结构说明，补充「UI 重设计后的测试层次（单元 / 组件 kittest / App 级 kittest / ignored 真模型）」，保留原有命令。
- `HANDOFF.md`：更新「当前状态」「待补验证」中已被本轮代码改变的事实（主题/主窗口/模态/抽屉/取消/指标），保留仍需 Windows 实机验证的项并明确列表；不得删除原「旧版与新版对比（#48）」未完成事实。
- 报告包含文档 diff 摘要；不在 `docs/` 下新增其它文档。

## 8. 验收标准

- [ ] `test_support.rs` 抽取完成，原 48+ 桌面用例全部迁移后通过且断言强度未降低（diff 核对）；单个 helper 无重复定义。
- [ ] 新增交叉用例 ≥ 8 条且与既有不重复（列出「场景 → 测试名」）；至少 3 条做了反向验证。
- [ ] 一致性 grep 报告齐全（色值、`copy_text`、`record_history`、`metrics` 构造点、旧字段/旧窗口、`#[ignore]`），偏差项如实列出（若生产代码有缺口，标明负责任务 ID 供主代理回派）。
- [ ] 全量命令（fmt/test/clippy/release build）通过；Windows 目标 check 与 ignored 测试结果或未运行原因已记录。
- [ ] `README.md`、`HANDOFF.md` 按 §7 更新；`git status` 干净、无 `target/`/模型/截图入库。
- [ ] 按七项格式汇报，覆盖矩阵总表合并所有任务。

## 9. 输出与汇报格式

七项格式，并在「变更摘要」附：测试总数变化（基线 → 最终）、新增用例清单与反向验证记录、一致性 grep 表、未运行项、需主代理回派的生产缺陷（含任务 ID 与复现）。「未完成/风险」明确列出仍待 Windows 实机/真模型验证项。
