# T05 · OCR 管线取消、阶段进度与热点性能优化

| 字段 | 值 |
|---|---|
| 子任务 ID | T05 |
| 波次 / 可并行对象 | W1，可与 T01 / T08 / T10 并行 |
| 分支 / worktree | `feat/t05-ocr-pipeline`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P0 · L（2.5–3.5 人日） |
| 前置依赖 | 无（W0 基线） |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T5；契约 `CONTRACTS.md` §2.5 |

## 1. 角色与目标

你是本仓库的 Rust 后端/并发工程师，只负责 **T05：给 OCR 管线补上可取消推理、阶段进度上报与检测/解码热点的内存优化**。
交付后：`OcrWorker` 能在推理中途被取消并在合理时间内返回；能上报 `Detecting`/`Recognizing{index,total}`；检测归一化缓冲与解码路径不再每帧分配大块内存；对外数值结果与现有实现一致。

**非目标**：不做任何 UI/面板改动（按钮与进度条由 T04B 接线，不要动 `ui()`）；不改 `OcrResult` 字段或新增 `OcrMetrics`（T06A）；不升级 ORT 版本（T10）；不改检测阈值、后处理、阅读顺序、`OcrOptions` 语义。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md` §1/§2.5/§4、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_REDESIGN_TASKS.md`「T5」；`UI_DESIGN.md` §5.1「识别中」状态。
3. 代码：
   - `crates/core/src/lib.rs`（`OcrBackend`、`OcrError`、`OcrStage`、`OcrRequest/OcrResult`、约 130–175 行）
   - `crates/core/src/worker.rs:15-174`（`State`、`submit`、`try_recv`、`shutdown`、`run`）
   - `crates/onnx/src/lib.rs:172-211`（`infer`、`with_first_output`、`run`）与 `crates/onnx/Cargo.toml`（ort `2.0.0-rc.15`）
   - `crates/paddle-ocr/src/lib.rs:159-199`（`recognize`、`bgr`）、`crates/paddle-ocr/src/detect.rs:10-36`（归一化缓冲 `vec![0.; 3*w*h]`）与 160–203（候选抑制）、`crates/paddle-ocr/src/lib.rs:300-313`（CTC `decode`）
   - `apps/desktop/src/main.rs:240-313`（`begin_request`/`decode_image`/`submit_image`）与 `441-478`（`logic` 轮询）
4. 测试资料：`crates/core` 现有 14 个测试（`worker.rs` 8 个、`lib.rs` 3 个、`image.rs` 3 个）；`crates/paddle-ocr` 26 个测试与 `tests/official.rs`（ignored，需要 `TIANRUO_PADDLE_MODELS`、`TIANRUO_OCR_FIXTURE`）；`examples/benchmark.rs`；模型目录约定见 `README.md`。

## 3. 职责边界

**必须做**
- core：`OcrEvent`、`OcrControl`、`OcrBackend::recognize_with`（带默认实现，旧 stub 不改即可编译）、`OcrError` 取消语义、`OcrWorker::cancel(generation)`、进度/结果事件读取入口。
- onnx：为推理提供可终止的 `RunOptions` 接入（按锁定的 `ort 2.0.0-rc.15` 实际 API 编译验证，例如 `Session::run_with_options` + terminate 标志），把"被终止"映射为取消错误而非普通后端错误。
- paddle-ocr：`recognize_with` 在检测前与每个 crop 前检查取消、上报阶段事件；复用归一化/裁剪缓冲、消除 `bgr()` 整图重建或复用其缓冲、CTC 解码预分配；结果数值与顺序与现状完全一致。
- desktop：`Desktop::cancel_ocr()`、在 `logic()` 里消费进度事件的最小接线（保持现有最新任务语义）。
- benchmark：输出各阶段耗时（兼容既有 JSON 字段）；记录前后数据。

**不得做**
- 不改 `main.rs` 的 `ui()`、不删/改 `error` 字段（T04B 负责）；不改 `OcrResult`/`TextBlock` 定义（T06A）；不改 `Cargo.toml` 依赖版本或 feature（T10）。
- 不放宽任何已有测试断言；不新增 `#[ignore]`。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `crates/core/src/lib.rs`、`crates/core/src/worker.rs`、`crates/onnx/src/lib.rs`、`crates/paddle-ocr/src/lib.rs`、`crates/paddle-ocr/src/detect.rs`、`crates/paddle-ocr/src/image_load.rs`（如需）、`crates/paddle-ocr/examples/benchmark.rs` |
| 允许写入（最小接线） | `apps/desktop/src/main.rs`：`begin_request`/`submit_image`/`cancel_ocr`（240–313 行范围）与 `logic()` 的 worker 轮询段（464–477 行） |
| 只读 | `apps/desktop/src/main.rs` 其余部分、测试段 `mod tests`、`crates/onnx/Cargo.toml`、`crates/paddle-ocr/tests/official.rs` |
| 禁止触碰 | `docs/`、其它任务拥有的文件、`Cargo.toml`/`Cargo.lock`、`apps/desktop/src/ui`（不存在） |

> 与 T10 的已知邻接：T10 只可能改 `crates/onnx/src/lib.rs` 约 28 行的版本提示文案，禁止改 `infer` 区域；你也不要去改该提示文案，冲突由主代理合并。

## 5. 实现要求

1. **取消语义**：`OcrWorker::cancel(&self, generation) -> bool` 仅对目标 generation 生效（排队中直接丢弃；执行中通过共享原子标志通知）；取消结果不得覆盖文本、不得写历史。`OcrError` 增加取消判定（变体或 `is_cancelled()`），`Cancelled` 不按"识别失败"处理。
2. **进度**：`recognize_with(&mut self, request, control: &OcrControl<'_>)`；`OcrControl` 提供 `is_cancelled()`、`report(OcrEvent)`；`OcrEvent` 见契约。worker 读取侧需 latest-only：旧 generation 事件/结果一律丢弃，不阻塞 UI。
3. **onnx**：`RunOptions` 的 terminate 标志在每次推理前按取消状态设置（注意复用与重置，避免一次取消污染下一次推理）；terminate 错误映射为取消错误。
4. **paddle-ocr 性能**：
   - `PaddleOcr` 持有可复用 `Vec<f32>` 缓冲（检测 NCHW 输入、识别 crop 输入），仅 `resize` 不重新分配；若消除 `bgr()` 成本过高，至少复用 `bgr` 的像素缓冲并文档说明，但禁止每次 `RgbImage::from_fn` 后立刻整图重采样两条全图遍历（目标：合并为一次归一化遍历或复用缓冲）。
   - `decode`：`String::with_capacity` 预估 + 避免每步临时分配；不得改变 CTC 输出规则。
5. **benchmark**：`benchmark -- <models> <fixture> tiny|small|medium <threads> <runs>` 输出保留既有字段并新增 `detect_ms`、`recognize_ms`（毫秒数值）。
6. 所有 unsafe/锁行为变化保持 `Send` 与线程命名 `tianruo-ocr` 不变；`shutdown` 仍等待在跑推理，除非已取消（取消后应尽快返回）。

## 6. 测试要求与测试资料

- `crates/core` 新增单测（放对应模块 `#[cfg(test)]`）：
  - 可取消 stub backend：轮询 `control.is_cancelled()`，收到 `cancel` 后返回取消错误；未取消时正常返回并上报 `Detecting` 与 `Recognizing{index,total}`。
  - worker：后台任务阻塞时 `cancel(gen)` 返回 true，并在 ≤200ms 内可观察到取消完成（用 `recv_timeout`/条件变量，不用固定 sleep）；取消后的新 generation 正常执行；旧 generation 取消不影响新任务；现有 8 个 worker 测试保持通过。
  - `OcrBackend::recognize_with` 默认实现回归：仅实现 `recognize` 的 stub 仍可走完整流程且不需要取消。
- `crates/paddle-ocr` 新增单测：
  - 进度序列断言（`Detecting` 后 `Recognizing` 的 `total` 等于检测框数、`index` 单调）；取消发生在检测前/识别中途时返回取消错误且不返回半成品 `OcrResult`。
  - 数值一致性：对同一合成图（可复用现有测试构造数据）优化前后 `OcrResult::blocks` 文本、顺序、confidence 完全一致（可写快照式断言）。
  - 缓冲复用：可在 `PaddleOcr` 上暴露测试可见的容量计数或在测试中断言连续两次调用不重新分配（按可行方式实现，避免为测试而暴露公共 API 时用 `#[cfg(test)]` 方法）。
- `crates/onnx`：取消标志已置位时推理前直接返回取消错误；未置位正常路径不变；现有 5 个测试通过。真 DLL 取消集成放 `#[ignore]` 仅在报告写手动验证结论（默认不新增 ignore，优先用 stub/单元覆盖）。
- 命令：

```bash
cargo fmt --all -- --check
cargo test -p tianruo-core -p tianruo-onnx -p tianruo-paddle-ocr --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
# 有模型与 ORT DLL 时（否则在报告写「未运行」并注明原因）
TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" TIANRUO_OCR_FIXTURE="$PWD/apps/desktop/tests/fixtures/ocr_sample.png" \
  cargo test -p tianruo-paddle-ocr --test official --locked -- --ignored
cargo run --release -p tianruo-paddle-ocr --features benchmark --example benchmark -- \
  "$HOME/.paddlex/official_models" apps/desktop/tests/fixtures/ocr_sample.png small 2 7
```

- 性能数据：同机同模型（small，2 线程）同输入前后各 ≥7 次，记录 p50/p95 与 detect/recognize 阶段耗时到 `benchmarks/ppocrv6-linux-smoke.md` 或新开 `benchmarks/ui-redesign-perf.md`（二选一，注明环境；无模型则写明未测，禁止编造数字）。

## 7. 文档要求

- `crates/core/src/lib.rs` / `worker.rs` 公共项 rustdoc 更新（取消契约、事件顺序、`OcrBackend` 默认实现说明）。
- `HANDOFF.md`「重要接口」处补充 `cancel`/`OcrEvent` 一句（如主代理已在其他任务改动同一段，保留最小 diff）。
- 性能数据文档见 §6；不新增其它零散文档。

## 8. 验收标准

- [ ] 取消：单测证明排队/执行中取消均生效、≤200ms 完成、迟到结果被丢弃、后续任务正常（给出测试名）。
- [ ] 进度：`Detecting`/`Recognizing{index,total}` 序列正确，旧 generation 事件不泄漏。
- [ ] onnx 取消映射：取消不落成普通推理错误。
- [ ] paddle 数值零回归：现有 26 测试 + 新一致性测试通过；`official` ignored 测试在有环境时通过（否则标注未运行）。
- [ ] benchmark 输出阶段耗时；前后对比数据（或未测说明）写入指定文档。
- [ ] `cargo fmt --all -- --check`、`cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 全绿；Windows 目标 `cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked`（工具链可用时）。
- [ ] 至少 1 条关键用例做过反向验证（如取消检查点删掉后测试变红）。
- [ ] diff 未越过 §4；报告含覆盖矩阵与 Seven-item 汇报。

## 9. 输出与汇报格式

按七项格式：分支与提交 / 变更摘要 / 文件清单 / 命令结果（含 benchmark 前后数值或未测原因）/ 覆盖矩阵 / 未完成与风险（真模型、Windows 行为、RT 取消在真模型上的表现）/ `CONTRACT_CHANGE_REQUEST`。提交前执行 `MERGE_GATE.md` §1 Gate S。
