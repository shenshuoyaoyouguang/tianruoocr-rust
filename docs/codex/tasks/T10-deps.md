# T10 · 依赖迁移：ort 离线收敛与 ONNX Runtime 1.32 升级

| 字段 | 值 |
|---|---|
| 子任务 ID | T10 |
| 波次 / 可并行对象 | W1，可与 T01 / T05 / T08 并行 |
| 分支 / worktree | `feat/t10-deps`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P1 · M（1–2 人日；若升级到 1.32 并做真模型回归按 L 计） |
| 前置依赖 | 无（W0 基线）；与 T05 在 `crates/onnx/src/lib.rs` 有邻接（见 §4） |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T10；`HANDOFF.md`「依赖升级（#47）」 |

## 1. 角色与目标

你是本仓库的构建/依赖工程师，只负责 **T10：让 `tianruo-onnx` 的 ONNX Runtime 依赖可离线复现，并评估/落地 ONNX Runtime 1.32 升级**。
交付后：非 Windows 目标不再在构建期联网下载运行时；Windows 侧要么完成 1.32 的 `api-32` 切换并把脚本/哈希/文档同步（`Cargo.lock`、`setup-onnxruntime.ps1`、`package-runtime.ps1`、`runtime.json`、README/HANDOFF），要么给出「ort rc 尚未提供 api-32」的可核查结论并记录到 HANDOFF。**两步都完成才算完成**。

**非目标**：不顺带升级 `image`、`eframe`、`tray-icon`、`windows` 等其它依赖；不改 OCR 算法/`infer` 逻辑（T05 的）；不改 UI 代码；不下载/提交模型权重。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md` §1/§4、`docs/codex/MERGE_GATE.md` §1。
2. `HANDOFF.md:146-150`（#47 原文）、`README.md`「Target / Current prototype / Testing and CI」段落、`docs/ui-design/UI_REDESIGN_TASKS.md` T10。
3. 代码与脚本：
   - `crates/onnx/Cargo.toml`（Windows: `ort = "=2.0.0-rc.15", default-features = false, features = ["load-dynamic","api-31"]`；非 Windows: `ort = "=2.0.0-rc.15"`）
   - `crates/onnx/src/lib.rs:1-60`（环境初始化、DLL 动态加载、错误文案约 28 行）、`111-140`（session builder）
   - `Cargo.lock` 中 `ort`/`ort-sys` 及传递依赖（`ureq`、`hmac-sha256`、`lzma-rust2` 等）
   - `tools/ci/setup-onnxruntime.ps1`、`tools/package-runtime.ps1`、`.github/workflows/ci.yml`、`.github/workflows/desktop-smoke.yml`
4. 测试资料：`crates/onnx` 5 个单测（含 `retry_after_installing_missing_runtime`）；`crates/paddle-ocr/tests/official.rs`（ignored，需模型）；桌面 `recognize_dropped_fixture`（ignored）；`benchmarks/` 记录格式。

## 3. 职责边界

**必须做**
- 步骤 1：非 Windows 的 ort feature 收敛为显式集合、关闭构建期下载路径（使用本机预置动态库/官方推荐的离线机制，以锁定的 `ort 2.0.0-rc.15` 实际 feature 为准），并同步 Linux/非 Windows 构建文档或 CI 步骤。
- 步骤 2：查证 `ort 2.0.0-rc.15`（或 crates.io 上可用的更新 rc）是否支持 `api-32`：
  - 若支持：切 `api-32`、更新 `Cargo.lock`、把两份 PowerShell 脚本的版本与 SHA-256 同步到 1.32.0 官方值，更新错误文案/常量与文档，并按 §6 跑回归。
  - 若不支持：保留 `api-31` + 1.31.0，把结论、查证依据（crate feature 列表/版本号）、复查条件写入 `HANDOFF.md` #47，并完成步骤 1。
- 保持 `crates/onnx/src/lib.rs` 除版本提示文案（约 28 行附近）与必要的 feature 条件编译外不做逻辑改动。

**不得做**
- 不改 `infer`/`with_first_output`/`run` 实现（T05 正在改）。
- 不修改 `crates/onnx` 以外的业务代码；不改测试断言来掩盖失败；不 `cargo update` 全量依赖（只允许迁移所需的最小 `Cargo.lock` 变化）。
- 不跳过「未运行」项：无 Windows 环境/无模型时如实标注，禁止编造 benchmark 数据。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `crates/onnx/Cargo.toml`、`Cargo.lock`、`tools/ci/setup-onnxruntime.ps1`、`tools/package-runtime.ps1`、`.github/workflows/ci.yml`、`.github/workflows/desktop-smoke.yml`（如需版本同步）、`README.md`（ORT 段落）、`HANDOFF.md`（#47 段落） |
| 允许写入（最小） | `crates/onnx/src/lib.rs`：仅版本提示文案/常量（约 28 行附近）；不得触碰 111–211 行 |
| 只读 | 其余全部 |
| 禁止触碰 | `docs/codex/`、`docs/ui-design/`、其它任务拥有的文件、模型权重 |

## 5. 实现要求

1. 非 Windows feature 收敛后，验证 `cargo tree -p tianruo-onnx -e features`（或 `--target` 等价检查）不再引入构建期下载类依赖（`ureq`/`hmac-sha256`/`lzma-rust2` 若仅由下载路径引入应消失）；若 ort 离线机制需要环境变量/系统库，写入 `README.md` 并在 CI 对应步骤设置。
2. `api-32` 可行性核查要给出确切证据：`ort` 的 `Cargo.toml`/feature 名、crates.io 版本（本机 cargo 缓存或查看 crate 源即可，不访问外网时以本地 `~/.cargo/registry` 为准并注明）。
3. 版本真源：版本号与 SHA-256 在 `setup-onnxruntime.ps1` 与 `package-runtime.ps1` 保持同步（最好单处定义或注释互相指向）；`runtime.json` 输出随版本更新。
4. 若升级 1.32：在脚本中写入官方发布页核对后的 SHA-256；`paddle-ocr`/桌面的兼容不依赖代码改动（动态加载），但错误文案中的最低版本描述需同步。
5. `Cargo.lock` 只包含本次迁移引起的必要变更；diff 中若出现无关包升级需逐个还原并说明。

## 6. 测试要求与测试资料

```bash
cargo fmt --all -- --check
cargo test -p tianruo-onnx --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo check --all-targets --workspace --target x86_64-pc-windows-msvc --locked   # 有目标时
# 离线验证（先确保依赖已在本机缓存）
cargo build -p tianruo-onnx --locked --offline
cargo tree -p tianruo-onnx -e features
```

- 若执行了 1.32 升级且本机具备模型与 1.32 DLL（`ORT_DYLIB_PATH`）：
  - `cargo test -p tianruo-paddle-ocr --test official --locked -- --ignored`（需 `TIANRUO_PADDLE_MODELS`、`TIANRUO_OCR_MODEL=small`、`TIANRUO_OCR_FIXTURE`）
  - `cargo test -p tianruo-desktop recognize_dropped_fixture --locked -- --ignored`
  - benchmark small 1 线程/2 线程各 ≥7 次，前后 p50/p95/RSS 记录到 `benchmarks/`（同机同模型同输入；p50 退化 >5% 视为不可接受，回退并在 HANDOFF 记录数据）。
- 若因环境缺 DLL/模型/Windows 而无法执行：逐项在报告写「未运行：原因」，并把需要人工完成的命令写进 `HANDOFF.md` 对应段落。
- 迁移逻辑本身需有可验证方式：至少用「`cargo tree` 输出对比」「脚本中版本/哈希 grep 一致性」「`Cargo.lock` diff 仅限预期包」作为自动化可复核证据；如脚本有纯逻辑（如版本解析）可补 Pester/文本断言以外的最小检查（仓库无 PowerShell 测试框架，不强制新增）。

## 7. 文档要求

- `README.md`：ORT 版本、非 Windows 构建方式（feature 收敛后的前置条件）。
- `HANDOFF.md` #47：结论（已升级 1.32 / 仍受限于 api-32）、查证依据、回归数据位置、复查条件。
- `crates/onnx/src/lib.rs` 版本提示文案与脚本一致。
- 不新增无关 Markdown。

## 8. 验收标准

- [ ] 步骤 1 完成：非 Windows 依赖树无构建期下载类依赖（附 `cargo tree` 摘要）；`cargo build -p tianruo-onnx --locked --offline` 通过；workspace 测试全绿。
- [ ] 步骤 2 有明确结论并落地：
  - 升级分支：`api-32` + 1.32.0 脚本/哈希/`runtime.json` 同步，README/HANDOFF 更新，且有可获得的回归结果或明确未运行原因；
  - 未升级分支：HANDOFF 记录查证依据与复查条件，版本保持 1.31.0 且两脚本一致。
- [ ] `Cargo.lock` diff 仅包含必要迁移项（报告中逐个列出变化的直接/传递依赖）。
- [ ] `cargo fmt --all -- --check`、`cargo test --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 全绿；diff 未越过 §4。
- [ ] 报告按七项格式输出，含覆盖矩阵（迁移项 → 验证命令/证据）与未运行项清单。

## 9. 输出与汇报格式

七项格式：分支与提交 / 变更摘要（明确写了「已升级 1.32」还是「受限于 api-32」）/ 文件清单 / 命令与证据（`cargo tree`、脚本一致性 grep、离线构建、回归数据或未运行原因）/ 覆盖矩阵 / 未完成与风险（真模型延迟未测、DLL 分发注意事项）/ `CONTRACT_CHANGE_REQUEST`。提交前执行 `MERGE_GATE.md` §1 Gate S。
