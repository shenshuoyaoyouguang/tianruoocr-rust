# docs/codex · Codex 并行开发提示词包（UI 重设计）

把「天若 OCR 桌面端 UI 重设计」拆成 14 个可并行子任务，每个子任务一个提示词文件、一个独立 worktree/分支、一次合并；主代理只负责调度、合并与闸门检查。

## 目录

| 文件 | 给谁 | 作用 |
|---|---|---|
| `ORCHESTRATOR.md` | **Codex 主代理** | 可直接粘贴的首条指令：基线准备、调度协议、波次与合并顺序、失败处理、最终汇报 |
| `CONTRACTS.md` | 主代理 + 所有子代理 | 文件所有权、G0 占位模块、冻结的公共接口、文案兼容表、契约变更流程 |
| `MERGE_GATE.md` | 主代理 + 所有子代理 | Gate S（提交前自检）与 G1–G5（主代理合并闸门）：一致性 / 覆盖率 / 可运行性 |
| `SUBTASK_TEMPLATE.md` | 写提示词的人 | 通用结构化模板（职责边界 / 输入输出 / 依赖 / 修改范围 / 测试资料 / 验收 / 汇报），含填写规则与迷你示例 |
| `tasks/T01-theme.md` … `T10-deps.md` | 各子代理 | 14 个已填好上下文的直接可执行提示词（见下表） |

## 任务与波次

| 波次 | 并行 | 提示词文件 | 合并顺序 | 说明 |
|---|---|---|---|---|
| W0 | 主代理 | `ORCHESTRATOR.md` §3 | — | 基线提交、`.gitignore`、G0 占位模块、建 worktree |
| W1 | 4 | `T01-theme.md`、`T10-deps.md`、`T05-ocr-pipeline.md`、`T08-windows-shell.md` | T01 → T10 → T05 → T08 | 主题基座、依赖/ORT、管线取消/性能、Windows 外壳 |
| W2 | 5 | `T02-widgets.md`、`T03A-platform-helpers.md`、`T04A-state-machine.md`、`T06A-metrics-contract.md`、`T07A-config-compat.md` | T02 → T03A → T04A → T06A → T07A | 组件库、平台对话框/时钟、状态机、指标契约、配置兼容 |
| W3 | 2 | `T03B-main-window.md`、`T07B-config-modals.md` | T03B → T07B | 主窗口布局/断点/编辑区；设置与导入模态 |
| W4 | 2 | `T04B-feedback-lifecycle.md`、`T06B-history-drawer.md` | T04B → T06B | 反馈区与生命周期接线；历史模型与 288px 抽屉 |
| W5 | 1 | `T09-test-infra.md` | T09 → G5 | 测试基建、交叉用例、一致性审校与文档收口 |

合计：10 个原始任务（`docs/ui-design/UI_REDESIGN_TASKS.md` 的 T1–T10）拆成 **14 个子任务**，波次间串行、波次内并发（峰值 5 个子代理）。拆分依据是按「文件所有权 + 依赖」切分，保证同一波次的子代理不写同一文件/同一函数；跨波次共享文件仅在 `main.rs` 等少量胶水处，由主代理在合并时裁决。

## 怎么用（两步）

1. **启动主代理**：在仓库根目录把 `ORCHESTRATOR.md` 全文粘贴给 Codex 作为首条指令。它会先做 W0（提交 `docs/`、`AGENTS.md`、`docs/codex/`、占位模块），再按波次派发 `docs/codex/tasks/*.md` 给子代理。
2. **如果手动跑单个子任务**（不走主代理）：在独立 worktree/分支里对 Codex 说：
   ```text
   阅读 AGENTS.md、docs/codex/CONTRACTS.md、docs/codex/MERGE_GATE.md，然后严格执行 docs/codex/tasks/T02-widgets.md。
   只改该任务允许写入的文件；完成后按任务 §9 的七项格式汇报并执行 Gate S。
   ```

> 提示：`codex` 会自动读取仓库根的 `AGENTS.md`；`ORCHESTRATOR.md` 第 4.1 节给出了兼容不同并发能力的派发模板（含 `codex exec` 等价命令示例）。

## 关键设计（为什么这样拆不会打架）

1. **接口先冻结**：`CONTRACTS.md` 先固定模块命名（`theme.rs`、`widgets/`、`panels/`、`state.rs`、`history.rs`）、公共签名、`main.rs` 区域归属；下游任务要么读已合入的源码，要么读冻结签名。
2. **占位模块先行**：W0 预建空的 `panels/*.rs`、`widgets/mod.rs` 等并由 `main.rs` 声明 `mod`，子代理只填充自己拥有的文件，不争抢 `mod` 行与 `panels/mod.rs`。
3. **一人一文件**：同一时间每个可写文件只有一个所有者（见 `CONTRACTS.md` §1 表）；共享的 `main.rs` 按函数/行段约定，冲突只在 G3/G4 合并时由主代理机械处理。
4. **依赖用波次表达**：视觉基座（T01→T02）、平台辅助（T03A）、纯逻辑（T04A/T06A/T07A）先行并行；接线类（T03B/T04B/T06B/T07B）后置；测试收口（T09）最后。
5. **验收全部可执行**：每个任务都绑定具体测试资料（fixture、stub helper、kittest 用法、模型/ORT 环境变量）、命令与「不可在本机验证项」标注要求；`MERGE_GATE.md` 强制一致性 grep、覆盖矩阵、反向验证与全量命令。

## 维护此提示词包

- 新增/修改任务：按 `CONTRACTS.md` 的变更流程先改契约与所有权表，再用 `SUBTASK_TEMPLATE.md` 新写一个 `tasks/Txx-*.md`，在 `ORCHESTRATOR.md` §5 波次表登记依赖与合并顺序。
- 任务文档中的代码行号基于 `main` @ `34f3459` 工作树；若主代理合并后行号漂移，以函数名/锚点文案为准，不要求子代理精确按行号改（任务里行号只用于快速定位）。
- 本目录不再维护第二份任务清单：原始 10 项任务的背景与验收仍在 `docs/ui-design/UI_REDESIGN_TASKS.md`，两者冲突时以实现契约 `CONTRACTS.md` 与设计规范 `docs/ui-design/UI_DESIGN.md` 为准。
