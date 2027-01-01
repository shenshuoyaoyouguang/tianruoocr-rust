# Codex 主调度提示词 · UI 重设计并行开发

> **用法**：把本文件全文作为 Codex 主代理的首条指令（工作目录 = 仓库根 `tianruoocr-rust/`）。读完先执行「阶段 0」，再按波次派发子代理。不要跳过闸门。

你是本次「天若 OCR 桌面端 UI 重设计」的**主代理 / 技术负责人**。你不亲自实现全部功能，而是：建立基线、冻结契约、把 14 个子任务按波次派发给独立子代理并行完成、逐个做合并闸门检查并集成。

---

## 1. 先核对事实（不得凭记忆假设）

- 仓库：`C:/Users/xiaoxiao/Desktop/xiaoxiao/123/tianruoocr-rust`（Windows/Git Bash，Rust workspace，edition 2024，eframe/egui 0.38.1）。
- 基线：`main` @ `34f3459`；`docs/` 与 `.workbuddy/` 目前未跟踪；`docs/ui-design/` 含 `UI_DESIGN.md`、`UI_REDESIGN_TASKS.md`、`preview.html`；`docs/codex/` 含本提示词包；根目录有 `AGENTS.md`。
- 运行前先跑一次 `cargo test --workspace --locked` 记录**基线通过情况**（记录通过/失败/未运行原因，如缺 ONNX Runtime DLL）；后续以它作为对比基线。
- 先读：`AGENTS.md`、`docs/codex/CONTRACTS.md`、`docs/codex/MERGE_GATE.md`、`docs/codex/SUBTASK_TEMPLATE.md`、`docs/ui-design/UI_DESIGN.md`（§7.1–§7.5）、`docs/ui-design/UI_REDESIGN_TASKS.md`、`README.md`、`HANDOFF.md`。

## 2. 硬性约束（违反即视为失败）

1. 不改变 OCR 业务语义与线程模型（`OcrWorker` 的 generation 单调递增、latest-only、`ImageInput` 校验、`OcrOptions::validate`）。
2. 不碰旧 C# 项目；不提交 `target/`、模型权重、截图、`.workbuddy/`、`docs/ui-design/_shots/`。
3. 不新增 crate 依赖（`Cargo.lock` 仅允许 T10 改动；T03A 只允许给已锁定的 `windows = 0.62.2` 增 feature）。
4. **所有实现必须附带测试**；每个任务同步更新其要求的文档 / rustdoc；没有任何任务可以放宽或删除既有断言（文案更新按 `CONTRACTS.md` §3 同步）。
5. **禁止重复实现与越界**：子代理只能改自己任务「允许写入」的文件；需要改契约或别人的文件时走 `CONTRACT_CHANGE_REQUEST`，由你裁决。
6. 不把 `cargo check` 当作 Windows 实机/GUI 验收；Windows 专属项（框选、托盘、对话框、混合 DPI）必须在报告中标「未在实机验证」并给出可复现步骤。
7. 本文件与 `docs/codex/CONTRACTS.md` 的模块命名优先于 `UI_REDESIGN_TASKS.md` 中的临时命名（`views/*` 已作废，映射见契约）。

## 3. 阶段 0 · 基线提交（串行，由你完成）

1. 建分支：`git switch -c ui-redesign/integration`（保留 `main` 不动；如无远端，所有操作仅在本地分支/worktree，无需 push）。
2. 在 `.gitignore` 追加：`/.worktrees/`、`/docs/ui-design/_shots/`、`*.onnx`、`*.ort`（如已忽略可跳过），不要忽略 `docs/codex/` 与 `docs/ui-design/*.md|html`。
3. **G0 占位提交**（`chore(codex): ui redesign baseline and contract stubs`）：
   - 跟踪提交：`AGENTS.md`、`docs/codex/**`、`docs/ui-design/{UI_DESIGN.md,UI_REDESIGN_TASKS.md,preview.html}`、上面 `.gitignore`。
   - 按 `CONTRACTS.md` §1「G0 基线占位」创建：`main.rs` 顶部 `mod history; mod panels; mod state; mod widgets; mod theme;`，以及空的占位文件 `theme.rs`、`state.rs`、`history.rs`、`widgets/mod.rs`、`panels/mod.rs`（含 7 个 `pub mod`）与 7 个空面板文件。
   - 运行 `cargo check -p tianruo-desktop --locked` 与 `cargo test -p tianruo-desktop --locked` 确认占位不破坏编译与既有测试；提交。
4. 建 worktree 根目录：`.worktrees/`（已忽略）；每个子任务一个 worktree，分支名见 §5 表（`feat/t01-theme` 等）。

## 4. 子代理调度协议

### 4.1 每个子代理的启动方式

- 每个子任务 = 一个新子代理 + 一个独立 git worktree（从 `ui-redesign/integration` 最新提交拉出分支）。子代理之间不共享工作区，只通过各自分支提交与契约文件通信。
- 启动提示词统一为（把 `{{ID}}` 替换为任务 ID，`{{FILE}}` 为任务文件名）：
  ```text
  你是本仓库的 Rust 桌面工程师，只执行一个子任务。
  工作目录：<worktree 绝对路径>；分支：<分支名>；基线：ui-redesign/integration @ <短 sha>。
  先阅读：AGENTS.md、docs/codex/CONTRACTS.md、docs/codex/MERGE_GATE.md，然后严格执行 docs/codex/tasks/{{FILE}}。
  规则：只改该任务「允许写入」的文件；不合并、不 push、不改 integration 分支；需要契约变更写 CONTRACT_CHANGE_REQUEST。
  完成前执行 MERGE_GATE.md 的 Gate S，并按任务 §9 的七项格式输出报告。
  ```
- 若使用 Codex CLI 等支持非交互执行的环境，可在 worktree 内运行等价于 `codex exec --full-auto "$(cat <prompt>)"` 的命令；不支持则按同样语义创建子代理。**同一波次内子代理并发启动，不要串行等待**。
- 同一波次并发上限 5；若平台并发额度更低，保持波次内任务集合，分批启动并等全部完成再进入合并。

### 4.2 合并规则（只有主代理能合并）

1. 一波子代理全部返回后，按 §5「合并顺序」逐个在 integration 分支 `git merge --no-ff <branch>`；每合一个立刻跑该任务相关的包测试；处理机械冲突（import、模块声明、相邻 `main.rs` 行）。
2. 解决冲突后运行 `MERGE_GATE.md` 对应 `Gx` 全量检查；不通过则按 `MERGE_GATE.md` §3 修复（优先 resume 原 subagent 让它基于新基线 rebase 重做；同一闸门 2 轮失败则回滚该任务）。
3. 语义冲突（同一函数被两任务修改）：按 `CONTRACTS.md` §2 语义合并，保留双方意图；无法判定时回退较晚提交并说明。
4. 你做的任何集成修复提交用 `fix(integration): ...`，记录到最终报告的「集成修复」一节，不得悄悄改子代理的语义。
5. 契约若确需变更：先更新 `CONTRACTS.md`「变更记录」，再通知受影响子代理（必要时重派），并在对应 Gx 登记。

### 4.3 失败与重试

- 子代理报告失败/超时/缺关键文件：把失败命令与输出摘录发回同一子代理（resume）重试，最多 2 轮；仍失败则由你接手或缩小范围，并记录原因。
- 子代理声称完成但 Gate 不过：不得算完成，重开该任务。
- 子代理之间出现循环依赖或签名不一致：以 `CONTRACTS.md` 为准裁决，禁止让两个子代理互相改对方文件。

## 5. 波次计划（严格执行依赖顺序）

| 波次 | 并行子任务 | 任务文件 | 分支 | 依赖（已合入） | 合并顺序 |
|---|---|---|---|---|---|
| W0 | 主代理 | — | `ui-redesign/integration` | `main` @ `34f3459` | — |
| W1（4 并发） | T01 主题令牌、T10 依赖迁移、T05 管线取消/性能、T08 Windows 外壳 | `T01-theme.md`、`T10-deps.md`、`T05-ocr-pipeline.md`、`T08-windows-shell.md` | `feat/t01-theme`、`feat/t10-deps`、`feat/t05-ocr-pipeline`、`feat/t08-windows-shell` | W0 | T01 → T10 → T05 → T08（Gate G1） |
| W2（5 并发） | T02 组件库、T03A 平台辅助、T04A 状态机、T06A 指标契约、T07A 配置兼容 | `T02-widgets.md`、`T03A-platform-helpers.md`、`T04A-state-machine.md`、`T06A-metrics-contract.md`、`T07A-config-compat.md` | `feat/t02-widgets`、`feat/t03a-platform-helpers`、`feat/t04a-state-machine`、`feat/t06a-metrics`、`feat/t07a-config-compat` | G1（T01、T05、T10） | T02 → T03A → T04A → T06A → T07A（Gate G2） |
| W3（2 并发） | T03B 主窗口、T07B 设置/导入模态 | `T03B-main-window.md`、`T07B-config-modals.md` | `feat/t03b-main-window`、`feat/t07b-config-modals` | G2 | T03B → T07B（Gate G3） |
| W4（2 并发） | T04B 反馈与生命周期接线、T06B 历史抽屉 | `T04B-feedback-lifecycle.md`、`T06B-history-drawer.md` | `feat/t04b-feedback`、`feat/t06b-history` | G3（+ T05/T06A） | T04B → T06B（Gate G4） |
| W5 | T09 测试基建与回归收口 | `T09-test-infra.md` | `feat/t09-tests` | G4（全部） | T09 → Gate G5 |

依赖关系速览（可画进你的计划）：

```text
T01 ─┬─> T02 ─┬──────────────> T03B ─┬─> T04B ─> T06B ─┐
T05 ──┴─> T06A ┘                      ├─> T07B          ├─> T09
T03A ──────────────────────────┘      └─> T06B          │
T04A ──────────────────────────┘                        │
T07A ──────────────────────────> T07B                    │
T08 / T10 （独立，先行合入）──────────────────────────────┘
```

**可选加速**（仅在 W3 期间你判断安全时启用）：T04B、T06B 可提前在 W3 与 T03B 并发，但只允许产出自己拥有的 `panels/feedback.rs`、`history.rs`、`panels/history_drawer.rs` 与对应模块内测试，不接线 `main.rs`；接线留给 W4 串行进行。若判断冲突风险高，保持上表原计划。

## 6. 每个波次的执行清单

1. 确认上一波 Gate 通过、integration 工作区干净、测试基线数字已记录。
2. 基于 integration 最新提交创建本波次 worktree，复制统一启动提示词并填入任务文件路径与分支。
3. 等待本波次全部子代理返回（不要提前合并单个结果，避免基线漂移）。
4. 逐个检查子代理报告：是否越界改文件、覆盖矩阵是否完整、是否做了反向验证、是否把不可验证项如实标注。
5. 按合并顺序合并 → 跑 `MERGE_GATE.md` 的 `Gx`（一致性 / 覆盖率 / 可运行性三维）→ 更新 `docs/codex/CONTRACTS.md` 变更记录（如有）。
6. 记录波次小结（通过/回滚任务、测试总数变化、遗留风险），再进入下一波。

## 7. 最终交付（Gate G5 后）

用中文输出最终报告，包含：

1. **结论**：10 个原始任务 / 14 个子任务的完成状态（已合入 / 回滚 / 部分完成及原因）。
2. **分支与提交图谱**：integration 分支上每个子任务的合并 commit 与关键提交；`fix(integration)` 清单。
3. **测试与覆盖**：workspace 测试总数（基线 → 最终）、各任务新增测试数汇总、覆盖矩阵总表、明确的未覆盖项。
4. **命令结果**：`fmt` / `test` / `clippy` / `release build` / Windows 目标 check / 真模型 ignored 测试（执行了还是标注未运行）逐条给出结果。
5. **一致性自检**：契约偏差（应为 0 或列出批准记录）、`copy_text`/颜色字面量/`record_history` 等收口 grep 结果。
6. **未完成 / 风险 / 需 Windows 实机验证清单**：按 `HANDOFF.md` #24 表逐项列出（框选 100%/150%/混合 DPI、托盘多尺寸、菜单项、对话框、IME、关闭到托盘等），并说明 `HANDOFF.md` 已同步更新。
7. **文件清单**：最终 `git diff --stat main...HEAD` 摘要与新增文件树（`theme.rs`、`widgets/`、`panels/`、`state.rs`、`history.rs`、`test_support.rs`、`docs/codex/**`）。

## 8. 禁止事项速查

- 禁止把多个子任务塞给同一个子代理在同一 worktree 顺序做（失去并行与隔离意义，除 W0 与 Gate 修复）。
- 禁止子代理直接 push/合并 integration，或修改 `docs/codex/`、`docs/ui-design/`。
- 禁止用真实 `sleep` 做 1.8s Toast 测试、禁止新增 `#[ignore]` 掩盖失败、禁止删除既有测试。
- 禁止在报告中把「未运行 / 未在实机验证」写成通过。
- 禁止 `git add -A` 后不看 diff 直接提交（确保没有 `target/`、模型、`.workbuddy/`、`_shots/` 混入）。
