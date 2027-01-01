# T07A · 配置兼容加固：`settings.ini` 容错与旧版 `my.Config` 编码兼容

| 字段 | 值 |
|---|---|
| 子任务 ID | T07A |
| 波次 / 可并行对象 | W2，可与 T02 / T03A / T04A / T06A 并行 |
| 分支 / worktree | `feat/t07a-config-compat`（独立 worktree，禁止合并/推送 integration） |
| 优先级 / 复杂度 | P1 · M（1.5–2 人日） |
| 前置依赖 | 无（W0 基线） |
| 复盘条目 | `docs/ui-design/UI_REDESIGN_TASKS.md` T7（兼容部分）；`HANDOFF.md`「操作注意事项」；契约 `CONTRACTS.md` §1 |

## 1. 角色与目标

你是本仓库的 Rust 逻辑工程师，只负责 **T07A：加固设置文件与旧版 OCR2 参数文件的读取兼容与校验**，不改任何界面。
交付后：
- `settings.ini` 支持 `version` 字段、未知键忽略、单值非法仅该项回退并产出 warnings（不再整文件失败弹窗）、损坏文件先备份为 `settings.ini.bak`、写入仍原子替换；提供 `Settings::validate` / `dirty` 判定等纯函数供 T07B 的表单使用。
- `legacy_config` 支持 UTF-8 / UTF-8 BOM / UTF-16 LE / UTF-16 BE 的 `my.Config`，非法编码报明确错误；`Preview` 提供「旧值 → 应用后值 / 是否被上限调整」的对比数据。

**非目标**：不做设置/导入模态 UI（T07B）；不改 `main.rs` 的启动分支与 `windows()`（T07B 负责接线）；不改变设置字段名、默认值、环境变量优先级（`TIANRUO_OCR_MODEL` / `TIANRUO_PADDLE_MODELS` > 设置 > exe 旁 `models/`）与文件路径 `%APPDATA%/TianruoOCR/settings.ini`；不新增依赖（roxmltree 已在用）。

## 2. 必读输入

1. `AGENTS.md`、`docs/codex/CONTRACTS.md` §1/§4、`docs/codex/MERGE_GATE.md` §1。
2. `docs/ui-design/UI_REDESIGN_TASKS.md` T7；`UI_DESIGN.md` §5.4 文案规范（导入错误/提示）；`preview.html` F/G 段（表单文案可选）。
3. 代码：
   - `apps/desktop/src/settings.rs`（1–167 行：`Settings` 字段、`settings_path`、`load`/`read`/`save`/`model`/`resolve`、现有测试 208–295）
   - `apps/desktop/src/legacy_config.rs`（1–182 行：`LegacyConfig`、`detection_limit`、`apply_to`、`parse_*`、`Preview`、`request`/`poll`、现有测试 185–383）
   - `apps/desktop/src/main.rs:138-144`（读取设置失败分支）、`main.rs:189-200`（`queued_drop` 与设置使用）、`main.rs:1097-1161`（设置/导入相关既有测试）
4. 测试资料：`settings.rs` 现有 2 个测试（读写往返/非法写保留旧文件、默认值/重启/环境变量优先级）；`legacy_config.rs` 现有 9 个测试（含 XML 样例、逗号小数、重复键、缺值、NaN/inf、0→4000 上限、`Preview` 并发丢弃旧结果）。

## 3. 职责边界

**必须做**
- `settings.rs`（模型/解析/校验层，**不要改 `Settings::ui` 函数体**，那是 T07B 的范围）：
  - 读取：按行 `key=value`，未知键忽略；新增可选 `version=`（缺省视为 v0 旧格式，保持兼容）；单值非法（模型名、线程数越界/非数字、目录含换行/非法等）→ 该项回退默认并记录 warning（`warnings: Vec<String>` 由 `load`/`read` 返回或提供 `SettingsLoad { settings, warnings }`），不再让整文件读取失败；无法按格式解析的损坏文件 → 先备份原文件为 `settings.ini.bak`（同目录，覆盖旧备份或带时间戳，二选一并文档说明）再回退默认并提供 warning。
  - 写入：保持临时文件 + rename 原子写；写入前 `validate`，非法值拒绝写盘并返回清晰错误；目录值含 `\r`/`\n` 拒绝；仍保留现有「写失败不破坏旧文件」语义。
  - 纯函数/API 供 T07B：`Settings::validate(&self) -> Result<(), Vec<FieldError>>`（或等价；字段级错误信息，中文可读）、`pub fn dirty(&self, saved: &Settings) -> bool`（或 `FieldDiff` 列表）、`Default` 保持现有默认值；`Settings::model()` 错误类型/文案不要破坏 T04B 的模型缺失展示。
- `legacy_config.rs`：
  - 读取按字节：去掉 UTF-8 BOM；检测 `FF FE`（UTF-16 LE）/`FE FF`（UTF-16 BE）并解码；无 BOM 但非合法 UTF-8 → 返回明确错误（包含「编码」字样）；其余按 UTF-8。
  - 保留 1 MiB 上限、`<OCR2>` 节、大小写精确的 key、逗号小数、重复键/缺值/NaN/inf 拒绝等既有规则。
  - `Preview` 提供结构化结果供对比卡使用：应用后的 4 项值、原始旧值文本、是否有被上限调整（`detection_limit: 0 → 4000` 标记 adjusted），并保留现有并发「只取最新请求结果、丢弃过期」行为与 `clear()`。
- 更新两个文件内的 `#[cfg(test)]` 适配新 API；不改既有测试意图。

**不得做**
- 不修改 `main.rs`（由 T07B 接线新的 `load` 返回值/警告展示；本任务不要让 `main.rs` 编译失败——**重要**：若改变 `Settings::load` 返回类型会破坏 `main.rs:138`，请保持 `Settings::load()` 签名兼容（如仍返回 `io::Result<Settings>`，warnings/版本通过新增 `load_with_warnings()` 或在 `Settings` 内附加字段？——推荐新增 `load_report() -> SettingsLoad` 并让旧 `load()` 委托以保持编译，T07B 再切换调用）。同理 `Preview` 新字段为增量时保持现有字段/方法可用，避免 main.rs 提前失配。
- 不改 `Settings::ui`（T07B 删除/替换）、不改 `Cargo.toml`/`Cargo.lock`、不改 `main.rs`。
- 不新增依赖；不删除现有错误语义中的关键文案（如 `detection_limit` 相关测试串）。

## 4. 代码修改范围

| 类别 | 文件 |
|---|---|
| 允许写入（拥有） | `apps/desktop/src/settings.rs`（`Settings::ui` 函数体 169–205 行除外）、`apps/desktop/src/legacy_config.rs` |
| 允许写入（最小） | 无（不改 `main.rs`） |
| 只读 | `apps/desktop/src/main.rs`、`crates/core/src/lib.rs` |
| 禁止触碰 | `docs/`、`Cargo.toml`/`Cargo.lock`、`main.rs`、其它任务拥有的文件 |

> 与 T07B 的衔接：本任务必须保持 workspace 可编译（`cargo test -p tianruo-desktop --locked` 绿），新增 API 用增量方式（旧方法保留并委托）；T07B 合入后会删除 `Settings::ui` 并改用你提供的新 API，在报告中写明给 T07B 的调用示例。

## 5. 实现要求

1. 字段回退粒度：模型名非法 → 回退 `medium`?（按现有 `Default` 实现，不改默认）、线程数非法 → 回退默认、`history_limit` 非法 → 回退默认、布尔值非法 → 回退默认；每个非法项产生 1 条 warning，格式含字段名与原值（截断到合理长度）。
2. `version`：写入时写 `version=1`；读取时缺失或 `0`/`1` 均接受；未知未来版本（如 `2`）记录 warning 但尽量按已知键读取；不认识的键继续忽略。
3. 编码兼容实现细节：
   - UTF-16 解码用 `char::decode_utf16` 并处理代理对错误（返回编码错误）；解出字符串后按 `&str` 走 roxmltree。
   - 空文件/仅 BOM：返回明确错误（保持现有错误类型：`Result<Preview 错误展示字段>` 需查看现有 `Preview` 状态字段并沿用）。
4. `Preview` 对比数据至少包含：4 项 key 名称（`maxSideLen`/`boxScoreThresh`/`boxThresh`/`unClipRatio`）、旧值、应用值、`adjusted_by_limit: bool`（或每项标记）；其错误状态保留中文原因并回显具体值/字段。
5. `Settings::load` 的行为兼容：签名不变或提供同名的旧函数；新的 `load_report` 返回 `{ settings, warnings, backups? }`。文档注释说明 T07B 应用哪个。
6. 不改变 `environment` 解析与 `model()` 的优先级/解析逻辑（T01 的测试仍应通过）。

## 6. 测试要求与测试资料

- `settings.rs` 新增单测（使用临时目录/显式路径，不污染真实 `%APPDATA%`）：
  - 旧格式（无 `version`）读取成功且默认值正确；`version=1` 写入后再读 round-trip。
  - 单个非法值（如 `cpu_threads=abc`、`cpu_threads=999`、`model=nope`、`history_limit=0`）仅该项回退默认，其它合法键保留，warnings 数量与关键字正确。
  - 损坏文件（乱码行/二进制内容）→ 回退默认 + 生成 `settings.ini.bak`（原内容保留）+ warning；若备份失败则仍能回退并给出 warning（不 panic）。
  - `validate` 边界：线程 0/256/257、历史 0/1/1000/1001、目录含 `\n`、模型非法；`dirty` 对相同/不同值判定。
  - 写入非法值被拒绝且旧文件未被破坏（沿用现有测试思路）。
- `legacy_config.rs` 新增单测：
  - 同一份 my.Config 分别编码为 UTF-8、UTF-8 BOM、UTF-16 LE、UTF-16 BE，解析出相同的 4 项检测参数与 `detection_limit` 行为（0→4000）。
  - 非 UTF-8 字节流（如无 BOM 的 `FF FE` 截断/孤立代理对）→ 编码错误，不 panic。
  - 对比数据：0 → 4000 时 `adjusted_by_limit == true`，非 0 值时 false；4 项旧值/应用值正确。
  - 现有 9 个测试的语义保持（含并发丢弃旧 Preview、解析错误、上限映射）。
- 命令：

```bash
cargo fmt --all -- --check
cargo test -p tianruo-desktop --locked
cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings
```

- 至少 1 条关键用例反向验证（如去掉 UTF-16 分支后编码测试变红）。

## 7. 文档要求

- `settings.rs` / `legacy_config.rs` 公共项 rustdoc：`load_report`/`validate`/`dirty`、编码支持列表、备份策略、`Preview` 对比字段语义、给 T07B 的集成示例注释。
- 不修改 README/HANDOFF（如行为有用户可见变化，在报告「文档建议」中列出供最终任务汇总，不直接改文档）。
- 不新增零散文档。

## 8. 验收标准

- [ ] `settings.rs` 保持 `main.rs` 当前编译通过（旧签名兼容），新增 API 可供 T07B 使用。
- [ ] 编码兼容 4 种输入解析一致；非法编码明确报错；`Preview` 对比数据含 0→4000 标记。
- [ ] 单值非法逐项回退 + warnings；损坏文件备份；写入校验；现有测试全部保持通过。
- [ ] `cargo fmt --all -- --check`、`cargo test -p tianruo-desktop --locked`、`cargo clippy -p tianruo-desktop --all-targets --locked -- -D warnings` 全绿。
- [ ] 至少 1 条关键用例反向验证；diff 仅 `settings.rs`、`legacy_config.rs`；按七项格式汇报（覆盖矩阵逐项列出「兼容场景 → 测试名」）。

## 9. 输出与汇报格式

七项格式；「变更摘要」包含给 T07B 的 API 清单与调用示例；「未完成/风险」列出 Windows 上真实 `my.Config` 样例兼容情况（如无真实样例，用合成编码样例覆盖并说明）；`CONTRACT_CHANGE_REQUEST` 如有写清。
