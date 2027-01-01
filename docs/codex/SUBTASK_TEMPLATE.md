# 子任务提示词模板（Codex 子代理通用骨架）

> 用途：把任意一个开发子任务写成**可直接粘贴给 Codex 子代理**的独立提示词。
> 规则：一个子任务 = 一个提示词文件 = 一个 worktree = 一个分支 = 一次合并。子代理看不到主代理的对话，只说它读得到的文件，所以本模板要求把上下文、边界、验收全部写进文件里。
> 下方 `{{...}}` 为必填占位符。`docs/codex/tasks/*.md` 是已按本模板填充的真实任务。

---

## 模板骨架（复制以下内容）

```markdown
# {{TASK_ID}} · {{任务标题}}

| 字段 | 值 |
|---|---|
| 子任务 ID | {{TASK_ID}} |
| 波次 / 可并行对象 | {{WAVE}}，可与 {{PARALLEL_TASKS}} 并行 |
| 分支 / worktree | `{{BRANCH}}`（worktree 由主代理创建，禁止合并到 integration 分支） |
| 优先级 / 复杂度 | {{P0/P1}} · {{S/M/L}}（约 {{N}} 人日） |
| 前置依赖 | {{依赖的 TASK_ID 及其合入的接口，或「无」}} |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` {{T1–T10}}；规范 `docs/ui-design/UI_DESIGN.md` {{章节}} |

## 1. 角色与目标（你要交付什么）

你是本仓库的资深 Rust 桌面工程师，只负责 **{{TASK_ID}}：{{一句话目标}}**。
完成标准：本任务范围内代码通过编译与测试、行为符合 `docs/ui-design/UI_DESIGN.md` {{章节}}、
契约符合 `docs/codex/CONTRACTS.md` §{{x}}，并按 §9 汇报。

**非目标（明确不做）**：{{列出最容易顺手做/重复做的 2–4 件事及归属任务}}。

## 2. 必读输入（按顺序读，读完再动手）

1. `AGENTS.md`（仓库规则）、`docs/codex/CONTRACTS.md`（冻结契约与文件所有权）、`docs/codex/MERGE_GATE.md`（提交前自检）。
2. `docs/ui-design/UI_DESIGN.md` {{具体小节与行号范围}}；`docs/ui-design/preview.html` 中 {{对应界面段}}。
3. 现有代码：{{文件:行号范围}}，重点看 {{函数/结构体}}。
4. 测试资料：{{现有测试名与位置、stub/helper、fixture 路径、是否需要模型/ORT}}。

## 3. 职责边界

**必须做**
- {{可验证的交付项 1}}
- {{可验证的交付项 2}}

**不得做**
- {{越界示例：不得修改其他任务拥有的文件 / 不得改 OCR 语义 / 不得新增依赖}}
- {{不得通过删除或放宽既有断言让测试通过}}
- 需要改契约或别人文件时：不要直接改；在报告里写 `CONTRACT_CHANGE_REQUEST`（理由 + 最小 diff 建议 + 受影响任务）。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | {{精确文件/目录}} |
| 允许写入（最小接线） | `apps/desktop/src/main.rs` {{具体函数或行号范围}} |
| 只读（可参考、不得改） | {{文件/目录}} |
| 禁止触碰 | `.workbuddy/`、`target/`、模型权重、`docs/ui-design/`、`docs/codex/`、其它任务拥有的文件 |

共享文件规则：只改上表允许的区域；若与其它任务的改动重叠，保持最小 diff，由主代理合并裁决。

## 5. 实现要求（要点，不锁死实现细节）

1. {{关键行为/算法/API，按 CONTRACTS §x 的签名与语义}}
2. {{交互/布局/状态细节}}
3. {{性能或兼容要求}}
4. 公共项写 rustdoc；不在 UI 代码写魔法色值/字号（取自 `theme` 令牌）。

## 6. 测试要求与测试资料

- 单元测试（{{模块}}）：{{覆盖的行为列表，逐条}}
- 交互/集成测试（kittest / 现有 harness）：{{场景列表}}
- 复用资料：{{helper 名称与位置、stub backend、fixture}}
- 运行命令：
  ```bash
  cargo fmt --all -- --check
  cargo test -p {{crate}} --locked
  cargo clippy -p {{crate}} --all-targets --locked -- -D warnings
  {{必要时 workspace / windows target 命令}}
  ```
- 需要真实模型或 Windows 实机的验证：写明步骤与「未在本机验证」标记，不得假装通过。

## 7. 文档要求

- {{更新哪个文档的哪一段：README / HANDOFF / benchmarks / rustdoc / 模块头注释}}
- 不新增与本任务无关的 Markdown 文件；决策与取舍写入代码注释或指定文档。

## 8. 验收标准（全部满足才算完成）

- [ ] {{可观察的行为 1}}
- [ ] {{可观察的行为 2}}
- [ ] 新增测试在实现被破坏时会失败（至少 1 条关键用例做反向验证，并在报告写明）
- [ ] 上述命令全部通过，且没有新增 `#[ignore]`
- [ ] `git diff --name-only` 未越过 §4 范围
- [ ] 文档已按 §7 更新

## 9. 输出与汇报格式（最终消息必须包含）

1. **分支与提交**：commit 列表（Conventional Commits，如 `feat(ui): ...`），无未提交改动。
2. **变更摘要**：改了什么、为什么、关键取舍。
3. **文件清单**：`git diff --stat` 级别的列表。
4. **测试与命令结果**：逐条命令 + 通过/失败 + 新增测试清单。
5. **覆盖矩阵**：`需求/公共项 -> 测试名`（表格）。
6. **未完成 / 风险 / 需人工验证项**：Windows 实机、真模型等逐项标注。
7. **CONTRACT_CHANGE_REQUEST（如有）**：无则写「无」。

## 10. 合并前自检

逐条执行 `docs/codex/MERGE_GATE.md` 的「Gate S：子任务提交前自检」并勾选；任何一项不通过不得声称完成。
```

---

## 填写规则（写提示词的人看）

1. **一个任务只有一个主人**：同一时间每个可写文件只能属于一个子任务；确有共享文件时，在 §4 写清允许改的函数/行号范围，并在 `CONTRACTS.md` 的所有权表登记。
2. **依赖写成「合入后可读」**：子任务只能依赖已经合入 integration 的接口，或 `CONTRACTS.md` 里冻结的签名；不要出现「等另一个子代理写完我再改」这种口头依赖，改用波次。
3. **验收必须可执行**：每条 `- [ ]` 都要能映射到一条 shell 命令、一个测试名或一段可复现的手工步骤，不写「体验良好」「性能更好」这类空话。
4. **测试资料写具体**：fixture 的相对路径、helper 名称、环境变量、被 `#[ignore]` 的测试怎么显式跑，都写清楚；不要把「跑整个 workspace」当唯一要求。
5. **越界优先级高于效率**：宁可让子代理提 `CONTRACT_CHANGE_REQUEST`，也不要让它顺手改别人的文件。
6. **控制任务体量**：预计改动超过 ~800 行或涉及 3 个以上 crate 时，按「纯逻辑/渲染/接线/平台」继续拆分，并重新排波次。
7. **模板可复用**：新任务只需填完骨架；`docs/codex/tasks/` 下现有 14 个文件是示例。

---

## 迷你示例（节选：一个虚构的 T11）

```markdown
# T11 · 状态栏网络延迟指示

| 字段 | 值 |
|---|---|
| 子任务 ID | T11 |
| 波次 / 可并行对象 | W3，可与 T04B 并行 |
| 分支 / worktree | `feat/t11-latency-badge` |
| 优先级 / 复杂度 | P2 · S（约 0.5 人日） |
| 前置依赖 | T02（widgets 已合入），T04A（state.rs 已合入） |
| 复盘条目 | 无；契约 `CONTRACTS.md` §2.4 |

## 1. 角色与目标
只负责在状态胶囊右侧追加延迟徽标：读取 `FeedbackModel.pill.detail` 中的毫秒数并用 `widgets::kbd`/等宽小字渲染。非目标：不改状态机、不改胶囊布局、不新增数据源。

## 2. 必读输入
AGENTS.md；CONTRACTS.md §2.2/§2.4；`apps/desktop/src/state.rs`；`apps/desktop/src/widgets/pill.rs`；测试 helper `harness_for`（main.rs:582）。

## 3. 职责边界
必须做：徽标组件与 1 条 kittest。
不得做：修改 `state.rs`、`widgets/pill.rs` 或 `theme.rs`。

## 4. 代码修改范围
允许写入：`apps/desktop/src/panels/feedback.rs`（仅徽标函数）；只读：其余全部。禁止：见 AGENTS.md。

## 5. 实现要求
`detail = Some("128 ms")` 时显示；`None` 时不占位；颜色取 `TEXT_TERTIARY`、字体取 Caption。

## 6. 测试要求与测试资料
在 `feedback.rs` 的 `#[cfg(test)]` 用 `Harness` 渲染 `area`，断言文案 `128 ms` 可查、无 detail 时节点不存在。
运行：`cargo test -p tianruo-desktop --locked`、`cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings`。

## 7. 文档要求
在 `area` 的 rustdoc 补充 detail 格式约定；不改 README。

## 8. 验收标准
- [ ] 有 detail 显示徽标、无 detail 不渲染
- [ ] 新测试做了反向验证（删掉渲染逻辑后测试变红）
- [ ] 命令通过、diff 未越界

## 9. 输出与汇报格式
按模板 §9 七项；无 `CONTRACT_CHANGE_REQUEST` 写「无」。

## 10. 合并前自检
执行 `MERGE_GATE.md` Gate S。
```
