# T06A · 识别结果契约升级：`OcrMetrics` 与计时/加权置信度

| 字段 | 值 |
|---|---|
| 子任务 ID | T06A |
| 波次 / 可并行对象 | W2，可与 T02 / T03A / T04A / T07A 并行 |
| 分支 / worktree | `feat/t06a-metrics`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P1 · M（1–1.5 人日） |
| 前置依赖 | G1（T05 已合入：`crates/core`/`crates/paddle-ocr` 的取消与进度代码已存在，不得回退） |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T6（契约部分）；契约 `CONTRACTS.md` §2.6；规范 `UI_DESIGN.md` §2.3/§5.4（字数·行数·耗时展示） |

## 1. 角色与目标

你是本仓库的 Rust 核心库工程师，只负责 **T06A：给 `OcrResult` 增加 `OcrMetrics` 并在 `paddle-ocr` 中产出真实计时/字数/行数/加权置信度**，同时把所有既有构造点升级到新结构。
交付后：任何消费方都能从 `OcrResult.metrics` 读到 `total_ms/detect_ms/recognize_ms/blocks/chars/lines/confidence`，且与 `OcrResult::text()` 定义一致；后续 T04B/T06B 只负责展示与历史存储。

**非目标**：不做历史抽屉/UI（T06B/T04B）；不改取消/进度/缓冲复用逻辑（T05 已做且已合并，禁止改动其行为）；不新增依赖；不改 `OcrOptions`、后处理、阅读顺序；不改 `apps/desktop` 的业务逻辑（仅可改其测试构造 helper 以适配新字段）。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md` §1/§2.6/§4、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_REDESIGN_TASKS.md` T6；`UI_DESIGN.md` §2.3 卡片头（96 字 · 4 行 · 0.72 s）。
3. 代码（**以 T05 合入后的最新源码为准**）：
   - `crates/core/src/lib.rs:57-98`（`OcrRequest`/`TextBlock`/`OcrResult`/`text()`/`merge_lines`）、`crates/core/src/worker.rs` 中的测试构造
   - `crates/paddle-ocr/src/lib.rs`（`impl OcrBackend for PaddleOcr` 的 `recognize`/`recognize_with`、`decode`/置信度计算，约 159–320 行）
   - `apps/desktop/src/main.rs` 测试段中所有 `OcrResult {` / `TextBlock {` 构造点（用 `grep -n "OcrResult {" apps/desktop/src/main.rs crates -r` 逐一找全，已知约在 `main.rs:615, 878, 1046` 附近）
4. 测试资料：`crates/core` 现有 14 测试；`crates/paddle-ocr` 26 测试 + `tests/official.rs`（ignored，需要 `TIANRUO_PADDLE_MODELS`、`TIANRUO_OCR_FIXTURE`）；`examples/benchmark.rs`。

## 3. 职责边界

**必须做**
- `crates/core`：按契约 §2.6 定义 `OcrMetrics` 并挂到 `OcrResult.metrics`；更新本 crate 内全部构造/断言；补指标语义单测。
- `crates/paddle-ocr`：`recognize`/`recognize_with` 用 `std::time::Instant` 量测 detect 与 recognize 两段（毫秒）；按最终文本计算 `chars`/`lines`；按字符数加权计算 `confidence`；更新本 crate 测试构造。
- 全仓库编译适配：所有 `OcrResult { .. }` 构造点（测试代码为主）补 `metrics: OcrMetrics::default()` 或具体值。
- `chars`/`lines` 与 `OcrResult::text()` 的关系写进 rustdoc 并由测试锁定。

**不得做**
- 不改 `OcrWorker` 的取消/进度/最新任务语义与 T05 新增的公共 API（若因新增字段必须改 `worker.rs` 的测试构造，仅改测试代码，不动运行逻辑）。
- 不改 `apps/desktop` 的非测试代码（`history` 字段、`receive` 等由 T04B/T06B 负责）；不改 `Cargo.toml`/`Cargo.lock`；不新增依赖（计时用 std）。
- 不删除/放宽既有测试断言；不 `#[ignore]` 任何测试。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `crates/core/src/lib.rs`（仅 `OcrMetrics`/`OcrResult` 及测试/文档相关段落；不动 `OcrEvent`/`OcrControl`/`OcrBackend` 行为）、`crates/paddle-ocr/src/lib.rs`（计时/指标计算；不动 T05 的取消检查/缓冲复用结构，除非计算 `chars/lines` 所需的读取） |
| 允许写入（最小） | `crates/core/src/worker.rs`、`crates/core/src/image.rs`（仅 `#[cfg(test)]` 中的 `OcrResult`/`TextBlock` 构造）；`apps/desktop/src/main.rs` 测试段（`#[cfg(test)] mod tests` 内的构造 helper 与断言） |
| 只读 | `crates/paddle-ocr/src/detect.rs`、`crates/paddle-ocr/examples/benchmark.rs`、`crates/onnx/**` |
| 禁止触碰 | `docs/`、`Cargo.toml`/`Cargo.lock`、`apps/desktop` 非测试代码、其它任务拥有的文件 |

## 5. 实现要求

1. `OcrMetrics` 字段与顺序按 `CONTRACTS.md` §2.6，派生 `Debug, Clone, Copy, PartialEq, Default`；`OcrResult` 增加 `pub metrics: OcrMetrics`。若 `OcrResult` 现有 derive 包含 `PartialEq`/`Eq`，保持兼容（`f32` 无 `Eq` 需相应调整并在报告中说明；`confidence: Option<f32>` 使 `Eq` 不可派生，可去掉 `Eq` 或按现状调整——先检查现有 derive，最小破坏原则）。
2. 指标语义（写进 rustdoc + 测试）：
   - `total_ms`：从开始处理请求到构造结果的整段耗时；`detect_ms`：检测调用段；`recognize_ms`：裁剪+识别循环段；三者关系允许 `total_ms + 1 >= detect_ms + recognize_ms`（毫秒截断/取整误差）。
   - `blocks`：`blocks.len()`；`chars`：`text().chars().count()`（含换行符？**按 `text().chars().count()` 统一，测试锁定**）；`lines`：`if text.is_empty() { 0 } else { text.lines().count() }`。
   - `confidence`：无块 → `None`；有块 → 以各块 `text.chars().count()` 为权重对 `block.confidence` 加权平均（权重和为 0 的情况回退为块平均或 `None`，实现内写明并用测试覆盖）；范围保持现有 `confidence` 语义（不重新归一化）。
   - 耗时取整统一为 `as_millis() as u64`（截断），测试避免依赖精确毫秒值（用不变量/范围断言）。
3. `paddle-ocr` 中 `Instant::now()` 计时放在 `recognize_with`/`recognize` 的真实路径上（`recognize` 若委托 `recognize_with` 不要重复计时）；空结果（无检测框）也要返回合法 metrics（blocks=0、chars=0、lines=0、confidence=None、耗时非负）。
4. 全仓 grep 确保没有漏改的 `OcrResult {` 构造点；优先提供一个测试辅助构造函数以减小后续破坏，但生产代码仍显式构造或 `..Default::default()`（`OcrResult` 不必实现 `Default`；如加 `OcrResult::with_metrics` 需 rustdoc）。

## 6. 测试要求与测试资料

- `crates/core` 新增单测：
  - `OcrMetrics::default()` 全零/`None`。
  - 语义：构造两块 `TextBlock`（含中文/emoji 与多行文本），断言 `chars`/`lines` 与 `result.text()` 推导一致；空 blocks 时 `chars=0, lines=0, blocks=0`。
  - 加权置信度：`[(text="ab", conf=0.5), (text="abcdef", conf=1.0)]` 等例子按字符加权结果断言（浮点用 `abs < 1e-6`）；空文本权重边界。
- `crates/paddle-ocr` 新增单测（不依赖真模型，可用现有 `decode`/加权函数/桩数据，或在 `recognize_with` 外层做 integration）：
  - `total_ms + 1 >= detect_ms + recognize_ms` 不变量（用实际调用或纯函数）；
  - 加权置信度与 `chars/lines` 与 `OcrResult::text()` 一致（若 `recognize_with` 单测成本高，测其纯函数 helper，但必须由 `recognize_with` 路径调用这些 helper，代码审查可确认）。
- 全仓编译回归：`cargo test --workspace --locked`（尤其 `apps/desktop` 测试构造 helper 更新后全绿）。
- 有模型时：`official` ignored 测试（若环境可用）验证真模型结果 blocks 指标合理（`confidence` 在 0..=1 或按现状范围、`chars > 0`）；无环境写明未运行。
- 命令：

```bash
cargo fmt --all -- --check
cargo test -p tianruo-core -p tianruo-paddle-ocr --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked   # 有目标时
```

- 至少 1 条关键用例（字符加权置信度或 lines 计算）做反向验证。

## 7. 文档要求

- `OcrMetrics` 各字段 rustdoc 必须写明定义与边界；`crates/core/src/lib.rs` 模块注释同步提及指标来源。
- `HANDOFF.md` 如已有「重要接口」段可追加一行 `OcrResult::metrics`（保持最小 diff，如与其它任务冲突由主代理合并）。
- 不写零散文档。

## 8. 验收标准

- [ ] `OcrMetrics` 字段与契约一致；`OcrResult.metrics` 已加入且全仓库无漏改构造点（附 grep 结果）。
- [ ] `chars`/`lines`/`blocks`/加权 `confidence`/耗时关系测试通过，语义与 `text()` 定义一致。
- [ ] `paddle-ocr` 真实识别路径填充 metrics（代码路径可核对：`recognize`/`recognize_with` 均经过计时与指标计算）。
- [ ] `cargo fmt --all -- --check`、`cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 全绿。
- [ ] 至少 1 条关键用例反向验证；diff 未越过 §4；七项格式汇报（覆盖矩阵逐字段列出测试名）。

## 9. 输出与汇报格式

七项格式；「变更摘要」说明 `OcrResult` derive 是否有调整及对下游影响；「未完成/风险」列出未运行的真模型测试；`CONTRACT_CHANGE_REQUEST` 写「无」或说明。
