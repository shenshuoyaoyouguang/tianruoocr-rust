# 合并闸门 · 一致性 / 覆盖率 / 可运行性（Gate S 与 G1–G5）

> 任何子代理在报告完成前执行 **Gate S**；主代理在每次把任务分支合入 `ui-redesign/integration` 时执行对应 **Gx**。
> 闸门失败时不得合并；同一闸门连续修复 2 轮仍失败，由主代理决定：缩小范围重派、回滚该提交或主代理手工收口（需在最终报告说明）。

## 0. 通用命令（仓库根执行）

```bash
# 子代理在自己 worktree 内执行（按任务范围可先用 -p 缩小，提交前至少跑一次全量）
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --release --locked
git diff --name-only origin/main...HEAD        # 或 ui-redesign/integration...HEAD
git status --short                              # 必须干净
```

- Windows 目标编译（具备工具链时必跑，否则在报告中写「未运行：缺 x86_64-pc-windows-msvc」）：
  `cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked`
- 真实模型回归（仅当环境已有模型与 ORT DLL 时执行；默认 `ignored`，不能用普通绿灯代替）：
  ```bash
  TIANRUO_PADDLE_MODELS="$HOME/.paddlex/official_models" TIANRUO_OCR_MODEL=small \
  TIANRUO_OCR_FIXTURE="$PWD/apps/desktop/tests/fixtures/ocr_sample.png" \
    cargo test -p tianruo-paddle-ocr --test official --locked -- --ignored
  ```
- 本机没有 Windows 实机/模型时：必须在报告「未完成 / 风险 / 需人工验证项」逐条列出，不得把 `cargo check` 描述成已通过实机验收。

## 1. Gate S：子任务提交前自检（子代理）

### S-1 一致性（契约与边界）
- [ ] `git diff --name-only` 只包含任务 §4「允许写入」的文件；未改 `docs/codex/`、`docs/ui-design/`、`Cargo.lock`（T10 除外）。
- [ ] 公共 API 与 `docs/codex/CONTRACTS.md` 对应签名一致；未私自改名/加参数/改返回语义。
- [ ] 无重复实现：未在别处重新定义其它任务拥有的类型/令牌（如另起一套颜色常量、另写一个 `StatusPill`）。
- [ ] 无新的魔法色值/字号（`apps/desktop/src` 除 `theme.rs` 外 grep `Color32::from_rgb(` / `from_rgba_unmultiplied(` 应为 0 命中，测试与 `Color32::WHITE/TRANSPARENT` 例外）。
- [ ] 文案变化已按 `UI_DESIGN.md` §7.4 / `CONTRACTS.md` §3 同步更新全部引用处（含测试断言）。
- [ ] 未新增依赖；未新增 `unwrap()`/`expect()` 于可恢复错误的 UI 路径（合理处需注释）。
- [ ] 无遗留 `todo!()` / `unimplemented!()` / 调试打印；TODO 注释带任务号。

### S-2 覆盖率（行为覆盖，不依赖数值工具）
- [ ] 报告包含「覆盖矩阵」表：本任务每个新增公共函数、状态转换、交互入口都对应至少一个测试名。
- [ ] 新增测试数 > 0；UI 组件/交互有新 `egui_kittest` 或用例说明无法无头验证的原因与手工步骤。
- [ ] 至少 1 条关键用例做过反向验证（临时破坏实现 → 测试变红 → 恢复），报告中写明用例名与结果。
- [ ] 未删除、未 `#[ignore]`、未放宽既有断言；仅当文案按契约更新时同步修改查询字符串。
- [ ] 测试不依赖真实等待（> 2s 的 sleep 视为不合格），不依赖本机绝对路径或外网。

### S-3 可运行性
- [ ] `cargo fmt --all -- --check`、`cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 全绿并附输出摘要。
- [ ] 文档已按任务 §7 更新；公共项有 rustdoc；模块头注释说明用途与边界。
- [ ] commit 信息符合 Conventional Commits（`feat(ui): ...` / `fix(ocr): ...` / `docs: ...`），分支内无未提交文件。

## 2. 主代理合并闸门（每一波结束执行一次）

### G1（W1：T01、T10、T05、T08 合入后）
1. 按 T01 → T10 → T05 → T08 顺序合并；逐个解冲突并跑对应包测试。
2. 一致性：`theme::apply` 已被 `main()`/启动路径调用且窗口尺寸为 720×520 / 最小 420×360；`crates/onnx` 非 Windows 依赖不再含下载类 crate（`cargo tree -p tianruo-onnx -e features`）；`OcrBackend::recognize_with` 默认实现仍让旧 stub 编译；`windows-platform` 新导出与占位模块并存。
3. 可运行性：全量命令通过；记录「当前 workspace 测试总数」作为后续基线。
4. 在 `docs/codex/CONTRACTS.md` 变更记录中登记任何经批准的契约调整。

### G2（W2：T02、T03A、T04A、T06A、T07A 合入后）
1. 顺序：T02 → T03A → T04A → T06A → T07A。
2. 一致性：`widgets/` 公共 API 与契约一致且 `state.rs` 不依赖 egui；`OcrMetrics` 已在 core 定义、paddle-ocr 填真实值、全部构造点编译；`dialog/clock` 三个函数 + `local_now` 可从 `tianruo_windows_platform` 根导出；`settings.rs`/`legacy_config.rs` 新测试覆盖编码与逐项回退；无两条并存的颜色定义。
3. 覆盖率：核对各任务覆盖矩阵无空缺（尤其 `state.rs` 转换表、`legacy_config` UTF-16/BOM、`widgets` 禁用态与无障碍名）。
4. 可运行性：全量命令通过；同时 `cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked`（如可用）。

### G3（W3：T03B、T07B 合入后）
1. 顺序：T03B → T07B。
2. 一致性：主窗口 `ui()` 只剩面板调用；三档断点纯函数与单测存在；`选择图片…` 走 `pick_image_file`；查找栏「未找到」文案与测试同步；`panels/mod.rs` 未被某个子任务私有化；设置/导入模态使用 `egui::Modal` 且互斥状态由 `Layer` 驱动；「导入旧版参数」已从工具栏移入设置。
3. 覆盖率：kittest 至少覆盖 720/600/420 三档、设置取消不写盘、导入读取预览、模态互斥。
4. 可运行性：全量命令通过。

### G4（W4：T04B、T06B 合入后）
1. 顺序：T04B → T06B（T06B 需基于 T04B 已改写的 `receive`/`record_history` 适配）。
2. 一致性（重点，出现冲突最多的闸门）：
   - `EngineState` 单一实现：`main.rs` 不再保留旧的 `error: Option<String>` 与 `EngineState` 定义，全部委托 `state.rs`。
   - `record_history` 只有一个写入口，签名为 `(&mut self, text: Arc<str>, metrics: OcrMetrics)`；`receive` 成功路径只在非空、非取消、非过期时写历史。
   - `copy_text` 收口：grep `copy_text` 只应出现在 `copy_with_toast`（及测试断言/clipboard 读取处）；工具栏/历史/自动复制均出现「已复制 N 个字符」toast。
   - `feedback.rs` 不再保留占位实现；删除 W3 遗留的旧状态 `label`/`colored_label` 分支；`Shell::set_status` 已由状态变化处调用（Windows 条件编译）。
   - 历史抽屉仅在 `show_history` 时渲染且窄屏为覆盖层，不影响编辑区最小宽度。
3. 覆盖率：新增 kittest 覆盖 识别中保留旧文本/取消、失败、空结果、重试/热重载、toast 1.8s 纯函数、历史载入编辑/清空/裁条数。
4. 可运行性：全量命令通过；手动检查 `cargo run -p tianruo-desktop`（有显示环境时）能启动且浅色主题生效。

### G5（W5：T09 合入后 · 最终闸门）
1. 一致性：旧测试 helper 全部迁移到 `test_support.rs`，`main.rs` 无重复 helper；`AGENTS.md`/`README.md`/`HANDOFF.md` 与实际一致；`HANDOFF.md` 的「待补验证」更新了本轮未做的 Windows 实机项（框选、托盘、IME、混合 DPI）。
2. 覆盖率：测试总数 ≥ 初始基线 + 各任务新增之和；每个子任务覆盖矩阵汇总为总表；无新增 `#[ignore]`（模型/实机用例除外且已有说明）。
3. 可运行性：`cargo fmt --all -- --check`、`cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo build --workspace --release --locked` 全部通过；Windows 目标 check 结果记录在案；`git status` 干净；`docs/ui-design/_shots`、模型权重、`target/`、`.workbuddy/` 未入库。
4. 输出最终交付报告：总 diff 统计、测试总数与新增清单、未做/风险清单、实机验收清单（按 `HANDOFF.md` #24 表）。

## 3. 冲突与回滚规则

1. 合并冲突只允许由主代理在 integration 分支解决；解决后重跑受影响包测试 + 全量 gate 命令。
2. 涉及语义的冲突（如同一函数两个任务都改）不得简单取一边：以 `CONTRACTS.md` 语义为准合并，两边意图都保留；无法判定时回退较晚的提交并要求子代理基于新基线重做。
3. 任何闸门失败，优先 `git revert -m 1 <merge>` 或 `git reset --hard <上一绿灯点>` 回滚该任务，再决定重派/修复；禁止带着红灯继续合并后续波次。
4. 主代理自己写的修复提交必须用 `fix(integration): ...` 并在最终报告「集成修复」一节逐条列出原因与内容，禁止悄悄修改子代理产出。
