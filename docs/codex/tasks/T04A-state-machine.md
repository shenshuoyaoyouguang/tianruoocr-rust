# T04A · OCR 生命周期状态机与反馈视图模型（纯逻辑）

| 字段 | 值 |
|---|---|
| 子任务 ID | T04A |
| 波次 / 可并行对象 | W2，可与 T02 / T03A / T06A / T07A 并行 |
| 分支 / worktree | `feat/t04a-state-machine`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P0 · M（1–1.5 人日） |
| 前置依赖 | 无（W0 基线占位 `state.rs` 与 `mod state;` 已存在）；按契约引用 T05 的取消语义，不直接依赖其代码 |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T4（逻辑部分）；规范 `UI_DESIGN.md` §5.1 状态矩阵、§5.4 文案；契约 `CONTRACTS.md` §2.4 |

## 1. 角色与目标

你是本仓库的 Rust 领域逻辑工程师，只负责 **T04A：把 OCR 生命周期的状态、错误分类、层级互斥与"状态 → 反馈模型"的派生逻辑做成不依赖 egui 的纯模块 `apps/desktop/src/state.rs`**。
交付后：T04B 只需做渲染与 I/O 接线；所有状态转换、模型缺失路径列表、空结果/失败/取消分类、Alert/Pill 文案映射都有单元测试兜底。

**非目标**：不改 `main.rs` 任何逻辑（T04B 负责集成）；不写 egui 绘制、不引用 `widgets` 或 `theme`；不改 `OcrResult`/worker；不实现 Toast 计时（在 `widgets::toast`，由 T02 提供）。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md` §1/§2.4/§3/§4、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_DESIGN.md` §5.1（全局状态矩阵）、§5.2（流程）、§5.4（文案规范）；`preview.html` E 段（模型未加载态）。
3. 现有代码：`apps/desktop/src/main.rs:44-177`（`Engine`、`check_model_files`、`EngineState::{Loading, Ready, Failed}`、`load_engine`）、`main.rs:315-353`（`receive`、历史裁减）、`main.rs:519-552`（旧状态/警告/错误文案）、`apps/desktop/src/settings.rs`（`model()` 错误形态）、`crates/core/src/lib.rs:131-160`（`OcrStage`/`OcrError`）。
4. 测试资料：`apps/desktop/src/main.rs:707-760, 828-900, 1046-1055, 1230-1270` 现有失败/空结果/重试用例的断言文案（用于对齐模型文案，不要求你改它们）。

## 3. 职责边界

**必须做**
- 按契约 §2.4 定义类型：`EngineFailure`、`EnginePhase`、`OutcomeKind`、`Layer`、`PillStatus`、`AlertSeverity`、`AlertAction`、`AlertModel`、`PillModel`、`FeedbackModel`。
- 提供纯函数（名称自定、rustdoc 完整）：
  - `EnginePhase` 转换/合法性；`Layer` 开关与互斥转换（打开 Settings 时关闭 Import，关闭回 `None`；打开历史不改变 `Layer`——历史由 `show_history` 布尔管理，不属于 `Layer`）。
  - 从 `Result`/错误文本/缺失文件列表构造 `EngineFailure` 的入口（`check_model_files` 的分拣逻辑可放到 `state.rs` 并可测：给定必需文件列表 + 存在性谓词 → `ModelMissing { missing }`）。
  - 完成结果分类：成功（非空）/ 空文本 / 失败（含 `OcrStage`）/ 取消 → `OutcomeKind`（或带错误信息的枚举）。
  - `FeedbackModel` 派生：输入（阶段/识别中/读图中/最近一次问题/警告列表/当前模型名与档位/线程数/是否可截图）→ 输出（`PillModel` + `Vec<AlertModel>` + `busy` + `can_cancel` + `progress_percent`）。
- 文案集中为常量/构造函数，至少覆盖 `UI_DESIGN.md` §5.4 与 `preview.html` 的关键串：模型缺失标题「模型文件缺失，无法开始识别」、说明「请检查模型目录，或确认下列文件存在且可访问：」、操作「重试加载模型」「检查模型目录」；失败标题「识别失败」、说明「识别引擎返回错误，已有文本未受影响。可重试或更换图片。」、操作「重试」「查看详情」；空结果「未识别到文字」+「选区中可能没有清晰文字，或文字过小。请调整选区后重试。」；保留旧文本提示；状态胶囊「就绪」「正在识别…」「模型加载中…」「模型未加载」「截图不可用」。
- 单元测试覆盖全部转换与派生矩阵。

**不得做**
- 不依赖 `eframe`/`egui`/`crate::widgets`/`crate::theme`（`state.rs` 保持纯 std + 可选 `tianruo_core` 类型；如需要 `OcrGeneration` 等避免直接引入也无妨，只要不反向依赖桌面 UI）。
- 不改 `main.rs`、`Cargo.toml`、其它任务文件；不定义 Toast/动画计时状态（属于 T02/T04B）。
- 不复制 `theme` 的颜色值；不实现渲染。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `apps/desktop/src/state.rs`（W0 占位文件，替换为完整实现） |
| 允许写入（最小） | 无（`mod state;` 已在 W0 基线） |
| 只读 | `main.rs`、`crates/core/src/lib.rs`、`settings.rs` |
| 禁止触碰 | `docs/`、`Cargo.toml`/`Cargo.lock`、其它任务拥有的文件、`main.rs` |

## 5. 实现要求

1. 模型缺失文案：`AlertModel.body` 保留 `UI_DESIGN.md` §7.4 兼容要求——标题可另起，正文需包含原错误串可被 `get_by_label_contains` 命中的关键片段（如「模型文件缺失」）；`mono_paths` 为相对/绝对缺失路径列表（顺序稳定：det onnx、rec onnx、rec yml、可选方向模型）。
2. 状态派生优先级明确并测试：模型失败 > 加载中 > 读图中 > 识别中 > 就绪；空结果与失败区别对待；取消后回到就绪（若存在旧文本则保留，不清空）；`can_cancel = 识别中 && 后端支持取消`（布尔由调用方传入，不在 state 里猜测）。
3. 提供 `OutcomeKind`/`CompletionView` 这类接收「是一个 completion」的数据的纯函数时，不要直接依赖 `OcrWorker`；用简单参数枚举（例如 `Result<&OcrResult, &OcrError>` 或自定义小结构）以便 T04B/T04A 测试不启动线程。
4. 所有公共类型 `#[derive(Debug, Clone, PartialEq)]`（必要时 `Eq`）；`Layer` 还需 `Default`（`None`）。
5. 注释中写明与 `UI_DESIGN.md` 章节的对应关系；不出现 `unwrap()`（除非测试）。

## 6. 测试要求与测试资料

- 纯单元测试（`state.rs` 内 `#[cfg(test)]`），建议覆盖：
  - `EnginePhase`/`EngineFailure`：Loading→Ready→Reloading→Ready/Failed、Failed→Reloading→Loading；`ModelMissing` 含 2 个缺失文件时 `mono_paths` 顺序与数量、根目录记录；`Runtime`/`LoadFailed` 的 `body` 含原始错误。
  - `Layer`：`None→Settings→Import`（互斥，一次只有一个）、`Import→None`、`Settings→Settings` 幂等、任意 → `None` 关闭；断言不存在同时 Settings+Import 的状态。
  - 结果分类：成功多块/空结果/失败（带 `OcrStage`）/取消 → `OutcomeKind` 及 Alert 形态（空结果为 Info/Warning 而非 Danger；失败为 Danger；取消不产生 Alert）。
  - `FeedbackModel`：6 种主状态（就绪、识别中、加载中、模型未加载、识别失败、空结果）逐一断言 pill 文案/状态、alerts 数量与标题、`busy`/`can_cancel`/`progress_percent`；带多条 warning（DPI、热键冲突）时 alerts 顺序稳定；旧文本保留提示存在性。
  - 文案断言包含：`模型文件缺失，无法开始识别`、`识别失败`、`未识别到文字`、`重试加载模型`、`检查模型目录`、`未识别到文字` 说明句，以及「当前进程未处于 Per-Monitor V2 DPI 模式，截图已禁用」原样保留。
- 运行：

```bash
cargo fmt --all -- --check
cargo test -p tianruo-desktop --locked
cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings
```

- 至少 1 条关键派生用例做反向验证（如把空结果错判为失败后断言变红）。

## 7. 文档要求

- `state.rs` 模块文档：类型关系图（文字版）、状态转换规则、文案来源（UI_DESIGN §5）、给 T04B 的集成提示（如何调用派生函数、哪些字段需要外部更新）。
- 不修改 README/HANDOFF；不新增文档文件。

## 8. 验收标准

- [ ] 契约 §2.4 的全部类型与必要条件存在且被 `main.rs` 可通过 `crate::state::*` 使用（不需要 T04A 改 main）。
- [ ] 状态转换、模型缺失分拣、结果分类、FeedbackModel 派生各有多条单测通过；关键文案与设计稿一致。
- [ ] `state.rs` 不引用 egui/widgets/theme；`cargo test -p tianruo-desktop --locked`（现有测试不受影响）、clippy、fmt 全绿。
- [ ] 至少 1 条关键用例反向验证；diff 仅 `apps/desktop/src/state.rs`；按七项格式汇报（覆盖矩阵列出「状态/转换 → 测试名」）。

## 9. 输出与汇报格式

七项格式；「变更摘要」给出最终公共 API 清单（类型、字段、函数签名），供 T04B/T03B 集成；`CONTRACT_CHANGE_REQUEST` 如有（例如发现契约字段不足）写清理由与最小 diff。
