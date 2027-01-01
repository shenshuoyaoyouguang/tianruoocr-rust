# 识别结果接入云翻译（百度通用文本翻译）· 实现方案

日期：2027-01-01。状态：已实施（2027-01-01），按第 7 节顺序完成；第 11 节的四个默认值已由用户确认直接采用。

本文只覆盖此前确认顺序里的第一步：**云翻译链路**。本地 ONNX 翻译模型（第二步）与术语表、整段翻译（第三步）不在本文范围。

## 先看结论

- 第一版接入**百度通用文本翻译**：`POST https://fanyi-api.baidu.com/api/trans/vip/translate`，`sign = MD5(appid + q + salt + 密钥)` 取 32 位小写；`q` 内用 `\n` 分隔多段，响应 `trans_result` 与请求段一一对应；单次 `q` 不超过 6000 字节（依据[官方接入文档](https://fanyi-api.baidu.com/doc_bd/21)）。`q` 先算签名，发送前才 URL 编码。
- 新增 `crates/translate`：分段、语言方向、分批、缓存、错误分类、百度协议全部是无网络、可单测的纯逻辑，加一个可注入的 `HttpTransport` 抽象。Windows 的 WinHTTP 实现放 `crates/windows-platform`。翻译跑在独立工作线程，不阻塞识别与界面。
- 触发方式第一版是**手动**点操作栏「翻译」按钮。结果在编辑区下方以**逐行对照**显示，可「复制译文」。历史、自动复制、剪贴板只处理原文，不掺译文。
- 密钥只存 Windows 凭据管理器；`settings.ini` 只放 `translate_provider`、`translate_target`、`translate_app_id`、`translate_consent`。密钥不进配置文件、日志、界面回显。
- 任何失败都**不动原文**：编辑区文本、历史、剪贴板保持原样。超时、网络不可达、HTTP 5xx、业务码 54003/54005 自动重试 1 次；仍失败给出可关闭横幅和「重试」按钮。

## 1. 已定决策与默认值

| 决策项 | 取值 | 理由 |
|---|---|---|
| 服务商 | 默认谷歌免密钥接口（`clients5.google.com`），百度通用文本翻译为可选需密钥后端；接口按 provider 抽象（详见 §12 追加） | 无密钥即可端到端验证；旧版配置已有「翻译API_百度」密钥字段，保留百度后端以兼容已有密钥 |
| 入口 | 操作栏常驻「翻译」按钮 | 翻译是主动动作，不抢识别流程 |
| 翻译单位 | 编辑区文本按行，一行为一段 | 逐行对照、复制译文都以行为单位 |
| 目标语言 | 设置项 `translate_target`：`auto` / `zh` / `en` / `ja` / `ko`，默认 `auto`；`auto` 规则：源为中文→`en`，否则→`zh` | 对应「看外文」与「把中文翻出去」两种最常见用法 |
| 触发方式 | 仅手动；识别后自动翻译留到后续版本 | 先保证可取消、可超时、不偷跑 |
| 密钥存放 | Windows 凭据管理器（Generic 凭据，目标名 `TianruoOCR/translate/baidu`） | 不落明文；旧版把 secret 明文写进 XML 是反例 |
| 隐私确认 | 设置里 `translate_consent` 默认开启（谷歌默认服务开箱可用，见 §12.3）；取消勾选后翻译按钮禁用并说明原因；显式保存的 `false` 读取时保持关闭 | 文字会发给第三方，必须明示；默认开启以避免默认服务不可用 |
| 平台 | 仅 Windows 可用；非 Windows 按钮禁用并显示「仅 Windows 可用」 | WinHTTP 属 Windows；非 Windows 的 OCR 本也只有拖图与选图 |
| 缓存 | 仅内存、会话内有效，不落盘 | 译文含截图原文，落盘会扩大隐私面 |
| 新增依赖 | `md-5`、`serde_json`（实施时锁定确切版本）；HTTP 不引第三方包，用系统 WinHTTP | 签名与响应解析必须可靠；TLS、系统代理交给系统 |
| 自动重试 | 仅对超时、网络不可达、HTTP 5xx、业务码 54003 / 54005 重试 1 次，间隔 1 秒；整次翻译总时限 20 秒 | 瞬时抖动可自愈；鉴权、额度类错误重试无意义 |

## 2. 链路总览

```text
点「翻译」
  → 前置检查（有文字 / 已配置 / 已同意 / 非目标语言）
  → 分段与分批（planner）
  → 查内存缓存（整段命中则跳过网络）
  → 提交翻译工作线程（带代次）
       逐批：签名 → 表单编码 → WinHTTP POST → 解析 trans_result
             失败 → 按策略重试 1 次 → 仍失败则整次失败
  → 全部成功：写缓存 → 结果回传
  → 桌面端校验（代次当前、编辑区文本与快照一致）
  → 逐行对照显示 → 「复制译文」/「重试」/「重新翻译」
```

| 环节 | 位置 | 核心职责 |
|---|---|---|
| 1 类型与抽象 | `crates/translate` | 请求、结果、错误分类、`Translator` / `HttpTransport` |
| 2 设置与密钥 | `apps/desktop/src/settings.rs`、`crates/windows-platform/src/credentials.rs`、`panels/settings_modal.rs` | 配置项、校验、密钥存取、设置界面 |
| 3 分段与分批 | `crates/translate/src/planner.rs` | 按行切段、语言方向、分组不超 6000 字节 |
| 4 百度适配器 | `crates/translate/src/baidu.rs` | 签名、表单编码、响应解析、错误码映射 |
| 5 HTTP 传输 | `crates/windows-platform/src/http.rs` | WinHTTP POST、超时、TLS、系统代理 |
| 6 缓存 | `crates/translate/src/cache.rs` | 命中跳过请求、上限淘汰 |
| 7 翻译工作线程 | `crates/translate/src/worker.rs` | 单在途、最新优先、代次隔离、重试与总时限 |
| 8 桌面流转 | `apps/desktop/src/main.rs`、`panels/*`、`state.rs` | 入口、状态机、失效规则、对照显示、复制译文 |

## 3. 分环节设计

### 环节 1：翻译类型与抽象层（`crates/translate`，新增）

**完成内容**：定义所有后续环节共用的类型，不含任何 IO。

```text
Lang { Zh, En, Ja, Ko }
TranslateRequest { generation: u64, texts: Vec<String>, to: Lang }
Translated { segments: Vec<String>, from: Lang, to: Lang, cached: usize }
TranslateError {
  NotConfigured, ConsentRequired, Unauthorized, QuotaExceeded,
  RateLimited, ContentRejected, UnsupportedLanguage, TooLong,
  Timeout, Network, Server, Protocol, Unknown{code: i32}, Cancelled,
}
trait Translator { fn translate(&mut self, req: &TranslateRequest, cancel: &CancelFlag)
                   -> Result<Translated, TranslateError>; }
trait HttpTransport { fn post_form(&self, url: &str, form: &[(String, String)],
                      timeout_ms: u32, cancel: &CancelFlag)
                      -> Result<HttpResponse, TransportError>; }
```

`TranslateError` 每个变体带 `retryable() -> bool` 与面向用户的中文说明（不含请求内容）。`CancelFlag` 用原子布尔，可跨线程共享。

**输入 → 输出**：无运行输入；作为其他环节的契约。

**依赖**：无（不依赖 `tianruo-core`，便于脱离 OCR 单测）。

**验收**：

- `cargo test -p tianruo-translate` 通过；`clippy -D warnings` 无警告。
- `FakeTransport` 可在测试里返回预设成功、各类失败与延迟，不访问网络。
- 错误变体到中文说明是一一映射，说明里不出现待翻译文本。

### 环节 2：设置与密钥

**完成内容**：

- `settings.rs` 新增字段：`translate_provider: TranslateProvider`（`Off` / `Google` / `Baidu`，默认 `Google`，详见 §12）、`translate_target: String`（默认 `auto`）、`translate_app_id: String`（默认空）、`translate_consent: bool`（默认 `true`，详见 §12.3）。
- 校验：provider 只能是 `off` / `google` / `baidu`；target 只能是 `auto`/`zh`/`en`/`ja`/`ko`；appid 只允许 ASCII 字母数字、长度 1–32，非法时给字段错误且不保存。非法值读取时回退默认并进 `warnings`，沿用现有回退规则。
- `crates/windows-platform/src/credentials.rs`：`save_secret(account, &str)`、`load_secret(account) -> Option<String>`、`delete_secret(account)`，用 `CredWriteW` / `CredReadW` / `CredDeleteW`，Generic 凭据，目标名固定 `TianruoOCR/translate/baidu`。非 Windows 返回 `None`。
- 设置界面新增「翻译」分组：翻译服务三选一分段（关闭 / 谷歌 / 百度；原稿为百度开关，后改为三选一，见 §12）、目标语言下拉选择（自动 / 中文 / 英文 / 日文 / 韩文）、AppID 输入框、密钥输入框（密码样式，只写不读回；已保存时提示「已保存，输入新密钥可覆盖」）、「测试翻译」与「清除密钥」按钮、隐私确认开关（「我已知晓文字将发送至百度翻译」）。
- 「测试翻译」用当前 AppID 与密钥输入发一句 `hello`（`to=zh`），结果显示在密钥行下方：成功为「翻译连接正常：hello → 中文」，失败为「测试翻译失败：原因」；不改写设置文件。

**输入 → 输出**：`Settings` 草稿保存 → 写入 `settings.ini` 与凭据管理器；读取 → `Settings` + `Option<secret>`。

**依赖**：环节 1 的错误分类；`windows` crate 新增 `Win32_Security_Credentials` 特性。

**验收**：

- 保存后重启，provider、target、appid、consent 仍在；密钥不出现在 `settings.ini`（测试直接读文件断言不含密钥串）。
- 密钥框不回显已存内容；「清除」后再次读取为 `None`，翻译按钮变为未配置态。
- 各类非法值有对应字段错误，不覆盖已保存文件。
- 非 Windows：编译通过，翻译相关入口显示不可用，不 panic。
- 实机：凭据管理器「Windows 凭据」里可见 `TianruoOCR/translate/baidu`，删除后设置页面显示未配置。

### 环节 3：分段、语言方向与分批（planner，纯函数）

**完成内容**：

- 输入编辑区当前文本（`&str`），按 `\n` 切成段：`Vec<Segment { line: usize, text: String }>`。空行与纯空白行保留占位、不发送。
- 源语言判断（用于 `auto` 与「已是目标语言」判断）：汉字字符占非空白字符比例 ≥ 0.3 判为中文，否则看假名判日文、谚文判韩文，其余判英文/未知。规则写死、可单测，不引入语言识别库。
- 解析目标语言：`translate_target != auto` 用设置值；`auto` 时中文→`en`，其余→`zh`。
- 已是目标语言：全部非空段判定为 `to` 时返回 `NothingToTranslate`，桌面端提示「内容已是目标语言」且不发请求。
- 分批：按段累计 UTF-8 字节数（含连接用的 `\n`），单批 ≤ 6000 字节。单段就超过 6000 字节时整次失败 `TooLong`（后续再支持句内拆分）。批次内保持原行号顺序。
- 输出 `Plan { from, to, batches: Vec<Vec<usize>>, segments: Vec<Segment> }`。

**输入 → 输出**：`(&str, TranslateProvider, target) -> Result<Plan, TranslateError>`。

**依赖**：环节 1 类型。无 IO。

**验收**：单测覆盖单行、多行、混合空行、纯空白、300 个短行触发多批、单段恰好 6000 字节、单段 6001 字节报 `TooLong`、中/英/日/韩/数字混合的判定、`auto` 方向、已是目标语言。所有用例不触网。

### 环节 4：百度适配器（签名、编码、解析，无 IO）

**完成内容**：

- 请求：`q`（批次内各段用 `\n` 连接，需断言段内无换行）、`from`（planner 判定结果的小写代码，或 `auto`）、`to`、`appid`、`salt`（每次请求随机 6 位十进制）、`sign = md5_lower(appid + q + salt + secret)`。签名用原始 `q`，之后才对表单值做 UTF-8 百分号编码；`Content-Type: application/x-www-form-urlencoded`。
- 解析：`serde_json` 解析；先看 `error_code`，非 `52000` 或缺省时按错误码表映射；成功时取 `trans_result[*].dst`，数量必须等于请求批次的段数，否则 `Protocol`。
- 响应体上限 1 MiB，超限按 `Protocol` 处理。
- 错误码映射表（按[错误码文档](https://fanyi-api.baidu.com/doc/28)）：

| 业务码 | 归类 | 可重试 |
|---|---|---|
| 52001 请求超时 | `Timeout` | 是 |
| 52002 系统错误 | `Server` | 是 |
| 52003 未授权用户 | `Unauthorized` | 否 |
| 54000 必填参数为空 | `Protocol` | 否 |
| 54001 签名错误 | `Unauthorized` | 否 |
| 54003 访问频率受限 | `RateLimited` | 是 |
| 54004 账户余额不足 | `QuotaExceeded` | 否 |
| 54005 长 query 请求频繁 | `RateLimited` | 是 |
| 58000 客户端 IP 非法 | `Unauthorized` | 否 |
| 58001 译文语言方向不支持 | `UnsupportedLanguage` | 否 |
| 58002 服务已关闭 | `Unauthorized` | 否 |
| 58003 IP 已被封禁 | `Unauthorized` | 否 |
| 90107 认证未通过或未生效 | `Unauthorized` | 否 |
| 20003 请求内容存在安全风险 | `ContentRejected` | 否 |
| 其他 / 无法解析 | `Unknown{code}` 或 `Protocol` | 否 |

**输入 → 输出**：`(Plan 的一批, appid, secret, from, to) -> Vec<(String, String)>`；`(HTTP 状态, 响应体) -> Result<Vec<String>, TranslateError>`。

**依赖**：环节 1、`md-5`、`serde_json`。

**验收**：

- 签名与编码：固定 `appid/q/salt/secret` 的签名向量比对；`q` 含中文、空格、`&`、`=`、`+`、换行时编码结果可逆且不含裸 `+`（表单里空格编码为 `%20`）。
- 错误码表逐条单测；返回体缺字段、`trans_result` 数量不符、非 JSON、空体、超 1 MiB 均落到明确变体。
- 解析测试样本含转义字符与多行结果，`dst` 与请求段一一对应。

### 环节 5：HTTP 传输（`crates/windows-platform/src/http.rs`，WinHTTP）

**完成内容**：

- `windows` crate 新增特性 `Win32_Networking_WinHttp`。实现 `HttpTransport::post_form`：`WinHttpOpen`（默认代理模式 `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`，失败退回 `DEFAULT_PROXY`）、`WinHttpConnect`（`fanyi-api.baidu.com`、`INTERNET_DEFAULT_HTTPS_PORT`）、`WinHttpOpenRequest`（`POST`，`WINHTTP_FLAG_SECURE`）、设置 `WINHTTP_OPTION_CONNECT_TIMEOUT` = 3000 ms、`WINHTTP_OPTION_SEND_TIMEOUT` / `WINHTTP_OPTION_RECEIVE_TIMEOUT` = 8000 ms、`WINHTTP_OPTION_SECURE_PROTOCOLS` 至少 TLS 1.2、禁用重定向到非 HTTPS；`WinHttpSendRequest` / `WinHttpReceiveResponse` / 循环 `WinHttpReadData`，读完或超 1 MiB 停止；每步检查 `cancel`。
- 错误归类：解析失败、连接失败 → `Network`；`ERROR_WINHTTP_TIMEOUT` → `Timeout`；TLS 握手失败 → `Network`；HTTP 状态 ≥ 500 → `Server`，其余非 200 按状态码映射到 `Network`/`Server`。不自动跟随非 HTTPS 重定向，不读系统证书以外的来源。
- 本轮不实现全量 WinHTTP REST helper，仅封装 POST 表单与读取响应，句柄用 RAII 保证释放。

**输入 → 输出**：URL、表单键值对、超时、取消标记 → `HttpResponse { status: u16, body: Vec<u8> }`。

**依赖**：环节 1 的 `HttpTransport` 定义（`windows-platform` 新增对 `tianruo-translate` 的依赖，单向，无环）。

**验收**：

- 非 Windows 平台该模块不编译，`translate` 仍可全量单测。
- Windows 实机：对真实端点用测试密钥发 `hello` 成功；拔网线或禁用网络后 8 秒内返回 `Timeout`/`Network`，不卡界面。
- 系统代理开启时请求走代理；关闭代理时直连。
- 取消标记置位后，最迟在一次读取循环内返回 `Cancelled` 并释放句柄。
- 日志不打印 `Authorization`、表单里的 `sign` 原串或 `q` 原文。

### 环节 6：缓存（`crates/translate/src/cache.rs`）

**完成内容**：内存缓存，键为 `(provider, from, to, normalized_text)`，`normalized_text` = 去首尾空白 + 连续空白折叠为单个空格；值为译文。容量 512 条，超出按写入顺序淘汰最旧（FIFO）。只缓存成功结果；取消、失败、`TooLong` 不写。缓存对象只存在于桌面进程内，不序列化。

**输入 → 输出**：`(键) -> Option<译文>`；`(键, 译文) -> ()`。

**依赖**：环节 1。

**验收**：整段命中不发请求；批次中部分命中时只把未命中段发出、返回后按原行号拼回；目标语言或 provider 变化后不串用；超过 512 条后最旧条目被淘汰；取消发生在写缓存之前时缓存不新增条目。

### 环节 7：翻译工作线程（`crates/translate/src/worker.rs`）

**完成内容**：仿照 `crates/core/src/worker.rs` 的 `OcrWorker` 模式，独立线程 `tianruo-translate`：

- 单在途请求 + 单待处理请求；新请求替换未开始的待处理请求，并调用旧请求的 `CancelFlag`。
- 代次单调递增（`TranslateGeneration`）；每次完成带代次回传，过期结果直接丢弃。
- 线程内流程：planner → 缓存拆分 → 逐批调用 `Translator` → 任一批最终失败则整次失败（已成功批的段写入缓存）→ 结果回传。
- 重试在批级别进行：可重试错误等 1 秒（每 50 ms 检查取消）后重试一次；总时限 20 秒从请求开始计时，超时后剩余批次直接以 `Timeout` 失败，不再重试。
- 取消：`cancel()` 置位当前请求的取消标记；批间、等待重试期间、读取循环内检查。**在途单次 HTTP 不强行中断**：结果到达后发现已取消则丢弃、不写缓存、不回传；这是与 OCR 真取消的已知差别，文档与提示如实说明。
- 线程 panic 按 `WorkerClosed` 语义上报，桌面端显示「翻译线程已停止」，识别不受影响。

**输入 → 输出**：`submit(TranslateRequest { generation, texts, to, config })`；`try_recv() -> Result<TranslateCompletion { generation, result }, ...>`。

**依赖**：环节 1、3、4、5、6。

**验收**：

- 单测（`FakeTransport`）：连续三次提交只处理最后一次；旧请求结果不落地；取消后迟到结果不产生回传；每类错误的重试次数与间隔符合第 4 节；总时限到点必须失败返回；重试等待期间取消立即结束。
- 验证缓存写入时机：失败批不写；成功批在整次失败时已写（供下次命中）。
- 与 OCR 并行：识别进行中提交翻译，二者互不阻塞，结果各自按代次校验。

### 环节 8：桌面端入口、状态与流转

**完成内容**：

- `action_bar::Action` 增加 `Translate`、`CancelTranslate`、`CopyTranslation`、`Retranslate`；操作栏在「复制全部」旁常驻「翻译」按钮（文字按钮，非纯图标，可查询名「翻译」）。悬停说明：`翻译当前文字（发送至百度翻译）`。禁用条件：未启用百度翻译、未填 AppID 或密钥、未确认隐私说明、非 Windows。禁用时悬停说明写明缺失项，例如「翻译未配置：到 设置 → 翻译 填写 AppID 与密钥」。翻译进行中按钮变为「取消翻译」。
- `Desktop` 新增字段：`translate_worker: Option<TranslateWorker>`、`translate_cache: Arc<Mutex<TranslateCache>>`、`translate_state: TranslateState`、`translate_generation: u64`、`translate_secret: Option<String>`（凭据的内存缓存）、`settings_secret: SecretDraft`、`translate_test: Option<Receiver<String>>`，以及测试注入的 `test_translator` 与 `translate_test_outcome`。`TranslateState`：`Idle` / `Translating { generation, snapshot }` / `Ready { snapshot, lines: Vec<Option<String>>, to: Lang }` / `Failed { snapshot, error }`；`lines` 与编辑区行号一一对应，空行为 `None`。
- 入口流程：点「翻译」→ 前置检查（已配置、已同意）→ `planner::plan` 分段分批（空文本/已是目标语言用短提示，超长用警告横幅）→ 首次使用时构建翻译线程（真实后端 `BaiduTranslator` + `WinHttpTransport`；测试注入替身）→ `translate_generation += 1`、取编辑区文本快照 → 提交 `TranslateJob { generation, provider, from, to, lines, batches }` → 状态 `Translating` → 主循环 `poll_translate` 收结果。
- 完成处理：代次不是当前代次 → 丢弃；编辑区当前文本 ≠ 快照 → 丢弃；成功 → `Ready`，按原行号对齐填入空行占位；`Cancelled` → `Idle`；其他失败 → `Failed` 并追加可关闭警告横幅，动作「重试翻译」。
- 复制译文：`Ready` 时启用「复制译文」，复制 `lines` 的 `Some` 译文用 `\n` 连接，空行保留为 `\n`；走现有 `copy_with_feedback(ctx, text, false)` 出口，短提示与失败横幅沿用现有文案规则；不修改编辑区、不写历史。
- 「重试翻译」横幅动作与译文区「重新翻译」都以当前编辑区文本重新发起（新代次），并清除旧的翻译失败横幅。
- 线程生命周期：首次翻译时惰性启动；保存设置后丢弃旧线程、下次翻译用新配置重建；在途请求被取消后迟到结果丢弃。

**输入 → 输出**：按钮事件 + 当前编辑区文本 → 对照译文视图与复制动作。

**依赖**：环节 1、2、3、6、7 与现有剪贴板出口、`AlertModel` / 横幅、`Toast`。

**验收**（界面测试，按现有 kittest 方式）：

- 无文字或未配置或未同意时按钮禁用；配置齐全且有文字时可点。
- 点击后出现译文区，逐行对照正确（含空行占位与多行对齐）。
- 「复制译文」写入剪贴板并显示「已复制 N 个字符」（N 含换行）；编辑区、历史、自动复制内容不变。
- 失败显示可关闭的警告/危险横幅与「重试」，编辑区文本、历史、剪贴板不变。
- 取消（点「取消翻译」或 Esc 关闭层）后迟到结果不改变界面。

## 4. 异常、重试与降级

| 场景 | 界面处理 | 自动重试 | 原文与状态 |
|---|---|---|---|
| 未配置（无 appid 或无密钥） | 按钮禁用，悬停说明缺项；点击入口不可达 | 否 | 不变 |
| 未勾选同意 | 同上，说明提到需在设置中确认 | 否 | 不变 |
| 文本为空 / 纯空白 | 按钮禁用 | 否 | 不变 |
| 已是目标语言 | 短提示 `内容已是目标语言，无需翻译` | 否 | 不变，无请求 |
| 单段超 6000 字节 | 警告横幅 `无法翻译：有一段文字超过 6000 字节，请拆分后重试` | 否 | 不变 |
| 网络不可达、DNS 失败、TLS 失败 | 横幅 `翻译失败：无法连接翻译服务。识别结果已保留，可稍后重试。` | 1 次 | 不变 |
| 单次请求超时 / 52001 | 同上，文案 `请求超时` | 1 次 | 不变 |
| 54003 / 54005 限流 | 横幅 `翻译服务繁忙，请稍后再试。识别结果已保留。` | 1 次（隔 1 秒）；仍失败则提示稍后再试 | 不变 |
| 52002 / HTTP 5xx | 横幅 `翻译服务暂时不可用，请稍后再试。识别结果已保留。`（`Server`） | 1 次 | 不变 |
| 未知业务错误码 / 非 5xx 的异常状态码 | 横幅 `翻译服务返回错误，请稍后重试。`（`Unknown`）或 `翻译服务返回异常，请重试。`（`Protocol`，解析失败、行数不符、4xx） | 否 | 不变 |
| 52003 / 54001 / 58000 / 58002 / 58003 / 90107 | 横幅 `翻译服务未授权或配置有误，请在 设置 → 翻译 检查 AppID 与密钥` | 否 | 不变 |
| 54004 余额不足 | 横幅 `翻译服务额度不足，请到百度翻译开放平台检查余额` | 否 | 不变 |
| 58001 语言方向不支持 | 横幅 `当前目标语言不受支持，请在设置中更换` | 否 | 不变 |
| 20003 内容安全拦截 | 横幅 `翻译服务拒绝了这段内容` | 否 | 不变 |
| 响应解析失败 / 行数不匹配 | 横幅 `翻译服务返回异常，请重试`（`Protocol`） | 否 | 不变 |
| 总时限 20 秒耗尽 | 实际实现复用 `Timeout` 文案 `翻译失败：请求超时。识别结果已保留，可稍后重试。`（未单列「耗时过久」文案） | 停止后续批次；单次尝试仍按 8 秒超时，总时限为软上限 | 不变 |
| 用户取消 | 回到 `Idle`，不提示失败 | — | 不变；迟到结果丢弃 |
| 翻译中编辑文本 / 新识别 / 载入历史 / 合并断行 / 换目标语言 | 取消任务，清空译文与错误 | — | 编辑区按各自既有流程 |
| 翻译线程停止 / 提交失败 | 横幅 `翻译线程已停止，识别不受影响`（`Disconnected` 或 `submit` 失败） | 否 | 不变 |
| 翻译后端内部 panic | 捕获为 `Protocol`，横幅 `翻译服务返回异常，请重试。`，线程继续服务 | 否 | 不变 |
| 部分批成功、后续批失败 | 整次按失败处理，已有的成功段进缓存；重试时只发未命中段 | 见上 | 不变 |

降级原则：

- 翻译是附加能力，任何异常都不能回滚或覆盖识别结果、历史、剪贴板与自动复制。
- 失败提示不回显原文或译文片段；含业务码的提示只出现在悬停详情里，不出现在主文案。
- 未配置/未同意时功能整体不可用，但应用其余部分与未加翻译前完全一致；`translate_provider=off` 是默认值，读写 `settings.ini` 的行为与旧版兼容（未知键忽略、缺键用默认）。

## 5. 状态互斥与失效规则

| 事件 | 对翻译状态的影响 |
|---|---|
| 开始新的识别（截图/拖图/选图） | 取消在途翻译；清空译文与错误；回到 `Idle` |
| 识别完成并替换编辑区 | 同上（结果已在上一步清空） |
| 手动编辑、查找替换、合并断行 | 取消在途翻译；清空译文（分段基准变了），保留原文 |
| 载入历史 | 同上 |
| 翻译中再次点「翻译」 | 取消旧任务，以当前文本发起新代次 |
| 修改并保存翻译设置（provider / target / appid / consent） | 取消在途翻译；清空译文；若关闭 provider 则按钮禁用 |
| 「复制全部」「合并复制」、自动复制 | 只处理原文，不受翻译状态影响 |
| 翻译完成 | 仅当代次为当前且编辑区文本等于快照时落地 |

## 6. 界面呈现与文案

- 译文区位置：编辑卡片内、原文编辑器下方，随内容自适应高度；窄布局下与原文同样纵向滚动，不挤压操作栏。
- 标题行：`译文 · 百度翻译 → 英文`（语言名按目标语言取中文名）；右侧动作「复制译文」「重新翻译」。
- 翻译中：标题行显示 `正在翻译…` 与「取消翻译」按钮，不显示骨架屏以外的占位；完成后原文行与译文行成对呈现，原文用次要文字色、译文用正文色；空行保留为空白间距。
- 失败：译文区不出现；在反馈区追加可关闭的警告横幅（`AlertSeverity::Warning`）与横幅动作「重试」。
- 短提示文案沿用「已复制 N 个字符」；不新增「翻译成功」类短提示。
- 无障碍名称：按钮「翻译」「取消翻译」「复制译文」「重新翻译」；译文区标题可被辅助技术读取。

## 7. 模块改动清单与实施顺序

| 顺序 | 文件 | 改动 |
|---|---|---|
| 1 | `Cargo.toml`、`crates/translate/Cargo.toml`（新增）、`Cargo.lock` | 新增工作区成员 `tianruo-translate`；锁定 `md-5`、`serde_json` |
| 2 | `crates/translate/src/{lib,planner,baidu,cache,worker}.rs` | 类型与抽象、分段分批、百度适配器、缓存、工作线程；测试替身放在各模块测试与桌面 `test_support` |
| 3 | `crates/windows-platform/Cargo.toml`、`src/credentials.rs`（新增） | `windows` 增加 `Win32_Security_Credentials`；凭据读写 |
| 4 | `crates/windows-platform/Cargo.toml`、`src/http.rs`（新增） | `windows` 增加 `Win32_Networking_WinHttp`；依赖 `tianruo-translate`；WinHTTP POST |
| 5 | `apps/desktop/src/settings.rs`、`panels/settings_modal.rs` | 新增四个设置项、校验、在界面中的保存与清理 |
| 6 | `apps/desktop/src/main.rs`、`state.rs`、`panels/action_bar.rs`、`panels/editor_card.rs`、`Cargo.toml` | 翻译按钮、状态机、轮询、译文区、复制译文；桌面依赖 `tianruo-translate` |
| 7 | `apps/desktop/src/test_support.rs`、`panels/translate.rs`、各测试 | 注入记录调用并逐段回显的 `FakeTranslator`；译文区渲染与按钮动作；界面与链路测试 |
| 8 | `docs/ui-design/UI_DESIGN.md`、`docs/README.md` | 同步入口、状态、文案与验收记录 |

## 8. 测试与验收

### 8.1 自动化

- 环节 1–4、6、7 的单元测试全部不触网，使用 `FakeTransport`；覆盖签名向量、编码、错误码映射、分批边界、缓存键与容量、重试次数与退避、总时限、取消时机、代次隔离。
- 桌面端测试：按钮禁用/启用条件；点击后译文逐行对照；空行占位；复制译文与短提示字符数；失败横幅与重试；取消与迟到结果；手动编辑、新识别、载入历史、保存设置各自清空译文；自动复制与「复制全部」内容不变；未配置/未同意状态。
- 设置测试：新增字段默认值、非法值字段错误、`settings.ini` 示例文本逐字节断言、旧版文件缺键时回退默认、密钥不写入 ini。
- 整工作区 `cargo test`、`cargo fmt --check`、`cargo clippy -- -D warnings` 通过。

### 8.2 Windows 实机

1. 设置页填写自己的 AppID 与密钥（不入库、不进文档），点「测试翻译」显示连接正常。
2. 识别 `ocr_sample.png`，点「翻译」，核对两行中文逐行变成英文，空行位置不变。
3. 点「复制译文」，粘贴到记事本核对与译文区一致；编辑区原文、历史、自动复制内容不受影响。
4. 断网后点「翻译」，确认约 8–9 秒内出现网络错误提示、有「重试」，恢复网络后点「重试」成功。
5. 填错密钥点「测试翻译」，确认提示未授权且不反复重试。
6. 翻译中取消、翻译中重新识别、翻译中编辑文本，确认旧译文不落地、界面与原文一致。
7. 对同一段文本连续点两次「翻译」，确认第二次不再发网络请求（缓存命中）。
8. 检查 `%APPDATA%/TianruoOCR/settings.ini` 与日志文件，确认没有密钥串与待翻译原文。

### 8.3 链路验收口径

从入口到流转整条链路满足以下全部条件才算通过：按钮触发产生一次带代次的翻译任务；同一文本第二次翻译不发请求；网络失败按策略重试且最终给出可重试提示；成功后译文按原行号逐行落地；复制译文走现有剪贴板出口并给出正确字符数；任何失败、取消、过期都不改变原文、历史、剪贴板与自动复制。

## 9. 不做什么

- 不做识别后自动翻译（留待后续开关）；不做整段/跨行合并翻译；不做术语表与本地模型。
- 不做磁盘缓存；不做多服务商同时配置与自动切换；不做代理手动配置（沿用系统代理）。
- 不改动识别、历史、自动复制、剪贴板的既有语义；不把译文写入历史或自动复制内容。
- 不在非 Windows 提供翻译传输；不内嵌任何密钥；不在日志、提示、错误信息中输出密钥或原文片段。

## 10. 实施记录

2027-01-01 已按本方案完成实现：

- 新增 `crates/translate`（`tianruo-translate`）：`Lang`/`TranslateTarget`/`TranslateProvider`、`TranslateError`（分类、`retryable`、`message`）、`Translator` 与 `HttpTransport` 抽象；`planner` 分段与按 6000 字节分批；`baidu` 签名、百分号编码、响应解析与错误码映射；`cache` 512 条会话内 FIFO；`worker` 单在途、代次隔离、每批最多重试 1 次（间隔 1 秒）、总时限 20 秒、取消在批间与读取循环生效；36 项单元测试。
- 新增依赖并锁定：`md-5 = 0.10.6`、`serde_json = 1.0.158`（仅 `tianruo-translate` 使用）；HTTP 未引第三方包，使用系统 WinHTTP。
- `crates/windows-platform`：新增 `credentials`（Generic 凭据 + LocalMachine，目标名 `TianruoOCR/translate/baidu`，含临时目标名往返测试）与 `http`（WinHTTP POST、连接 3 秒、读写 8 秒、TLS 1.2+ 尝试、禁止 HTTPS→HTTP 重定向、1 MiB 响应上限、读取循环检查取消）；启用 `Win32_Networking_WinHttp` 与 `Win32_Security_Credentials` 特性。`live_baidu_probe` 忽略测试已手动执行：真实请求返回 `{"error_code":"52003","error_msg":"UNAUTHORIZED USER"}`，证明 HTTPS、表单与响应读取正常（未使用真实密钥）。
- `apps/desktop`：设置新增四个字段与逐项回退、`translate_app_id` 校验；设置窗口新增「翻译」分组、密钥草稿、清除与测试翻译；操作栏「翻译/取消翻译」；`TranslateState` 状态机与 `poll_translate`；`panels/translate.rs` 逐行对照译文区与复制译文；失败横幅「重试翻译」；编辑、合并断行、替换、载入历史、新识别与保存设置都会取消并清空译文。
- 测试：桌面端 213 项通过、2 项既有忽略（新增翻译相关用例覆盖配置门槛、空文本禁用、成功对照与复制、失败横幅重试、编辑/历史/新请求作废、取消与迟到丢弃、同语言/超长不触网、设置保存与密钥不落盘、清除密钥、测试翻译、谷歌默认服务与设置切换）；`tianruo-translate` 43 项、`tianruo-windows-platform` 33 项通过（2 项真实网络默认忽略）。`cargo fmt --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；工作区测试在指定 `ORT_DYLIB_PATH` 指向 1.32.0 运行库后全部通过。
- 与设计稿的差异：百度服务在设置里用开关「启用百度翻译」而不是下拉；目标语言用下拉选择（ComboBox）而非分段控件（分段控件只支持固定三项）；失败横幅动作文案为「重试翻译」以避免与 OCR 的「重试」重名；`TooLong` 与 `Empty` 由本地前置检查直接返回，不发请求；总时限 20 秒为软上限（单次尝试固定 8 秒超时，最坏约 28 秒返回）；总时限耗尽与单次超时共用 `Timeout` 文案；后端 panic 被捕获为 `Protocol` 且线程继续服务；翻译中再点入口不会触发新任务（按钮此时已变为「取消翻译」）；`begin_translation` 发起前会 `trim()` 每行文本；`detect_lang` 先判谚文/假名再按「汉字占（汉字+英文字母）比例 ≥ 0.3」判中文，分母不含数字与标点。
- 本轮用 4 个只读子代理交叉审核（translate 核心、windows-platform、桌面集成、文档与规格一致性），已修复：`WinHttpOpen` 的代理名未以 NUL 结尾；TLS 协议选项误设在 request 句柄（改为会话句柄设 TLS 1.2+，失败退回 TLS 1.2）；端口为 0 时按协议回退 443/80；`timeout_ms` 钳制到合法正值；发送后、接收响应前补取消检查；新代次 `submit` 取消在途旧任务；`close` 取消在途任务；写缓存持锁后再查取消；迟到结果丢弃后状态回到 `Idle`；空文本禁用「翻译」按钮并补测试；「测试翻译」尊重待清除的密钥；重新打开设置只清理上次翻译测试状态；非 Windows 死代码告警与测试平台保护。文档修正了 `UI_DESIGN` 中「AppID 不写入设置文件」的错误说法。
- 尚未验证：使用真实 AppID 与密钥的端到端翻译、真实限流/额度不足响应、Windows 实机凭据管理器界面查看与删除、非 Windows 平台的编译与行为（CI 仅 `windows-latest`）；凭据往返测试若中途断言失败可能残留临时目标名的凭据，需手工清理。

## 11. 已确认的默认值

用户于 2027-01-01 确认按下列默认值直接实施：

1. 「翻译」为操作栏常驻文字按钮，不放进「文字工具」菜单。
2. 目标语言默认 `auto`（中文→英文，其他→中文）。
3. 密钥存 Windows 凭据管理器，不写 `settings.ini`。
4. 第一版翻译只支持 Windows，非 Windows 禁用入口并说明。

## 12. 追加：谷歌免密钥后端成为默认服务（2027-01-01）

无百度密钥时用户无法验收翻译链路，追加免密钥的谷歌后端，并设为默认服务；百度保留为可选、需 AppID 与密钥的后端。原第 1、3 节关于「默认 Off、唯一百度」的表述由本节取代。

### 12.1 接口与实现

- 端点：`POST https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=<源>&tl=<目标>`。`client`、`sl`、`tl` 必须放在查询串（放进表单会被重定向到限流页）；待翻译文本按行作为重复的 `q` 表单字段。语言代码映射：中文 `zh-CN`、英文 `en`、日文 `ja`、韩文 `ko`。
- 响应：显式源语言时为纯字符串数组 `["译文1","译文2"]`；自动检测时为 `[["译文","检测语言"], ...]`。解析兼容两种形态，元素数量必须与请求一致，否则 `Protocol`。空数组与超过 1 MiB 响应按异常处理。
- 状态码映射：`429` → `RateLimited`（可重试 1 次）；`5xx` → `Server`（可重试 1 次）；其余非 200（如 403 或反爬 302 后的 HTML）→ `Protocol`（不重试）。连接/超时沿用 `TransportError` 映射。
- 新增 `crates/translate/src/google.rs`：`GoogleTranslator` 实现 `Translator`，内部复用 `HttpTransport`、`ATTEMPT_TIMEOUT_MS`（8 秒）、工作线程的重试与缓存；缓存键的 `provider` 为 `google`，与 `baidu` 互不串用。
- `TranslateProvider` 增加 `Google`：`ALL = [Off, Google, Baidu]`，`as_str` / `parse` / `label`（「谷歌翻译」）。`settings.rs` 默认 `translate_provider = Google`；缺键的旧设置文件读取后也默认谷歌；非法值仍逐项回退默认并进 warnings。
- 桌面端：
  - `translation_unavailable`：关闭 →「翻译未开启：到 设置 → 翻译 选择翻译服务」；谷歌只需隐私确认（缺省提示「翻译未启用：到 设置 → 翻译 确认文字将发送至谷歌翻译」）；百度还需 AppID 与密钥。
  - `translate_translator` 按服务构造 `GoogleTranslator` 或 `BaiduTranslator`；`TranslateJob.provider` 取当前服务名；「测试翻译」对谷歌无需填写 AppID 与密钥，直接发送 `hello`（en→zh）；译文区标题按当前服务显示「译文 · 谷歌翻译 → 英文」或「译文 · 百度翻译 → 英文」。
  - 设置界面：翻译服务改为三选一分段（`翻译服务 关闭 off`、`翻译服务 谷歌 google`、`翻译服务 百度 baidu`，默认谷歌）；隐私确认文案随所选服务变化（「我已知晓文字将发送至谷歌翻译」/「…百度翻译」）；AppID、密钥、清除密钥保留给百度，说明文字注明谷歌不需要。
- 隐私与风险：文字会发送给第三方（谷歌或百度），隐私确认默认开启、可在设置中取消勾选（详见 §12.3）；谷歌端点是对外非公开约定的网页接口，无服务承诺，可能限流、变更或在中国大陆网络不可直连；设置描述中已注明「谷歌为免密钥的非官方接口，可能限流或变更」。

### 12.2 验证记录

- 单元测试：`crates/translate` 新增 7 项谷歌用例（URL 与重复 `q` 表单、语言代码映射、两种响应形态、畸形响应与大小上限、数量不符、HTTP 状态与传输错误映射、空请求不触网），总数 43 项通过。
- 桌面测试：新增 `google_translation_is_default_and_works_without_keys` 与 `settings_translation_service_defaults_to_google_and_switches_to_baidu`；更新配置门槛与保存设置用例；桌面端 213 项通过（2 项既有忽略）。
- 真实网络：在 `crates/windows-platform` 增加忽略测试 `live_google_probe_translates_text`，手动执行通过——WinHTTP 直连返回 `["你好世界"]`（约 0.5 秒），无需代理、无需密钥。微软官方 API 需订阅密钥（不带密钥返回 401），Edge 免费取令牌端点当前返回 404，故未接微软。
- 尚未验证：谷歌端点限流（429/反爬页）下的真实表现与重试效果；带真实密钥的百度端到端验收；非 Windows 平台编译。

### 12.3 修复：默认可用与常驻双语对照面板（2027-01-01 当日追加）

用户实测反馈两点：默认状态下「翻译」按钮灰色不可点；点不了时整个界面也没有翻译框，无法对照原文与译文。根因：默认服务虽是谷歌，但 `translate_consent` 默认 `false` 使入口被隐私确认门禁；译文区只在 `Translating` / `Ready` 时才挂载，空闲与失败状态都不显示。修复如下：

- **默认可用**：`Settings::default().translate_consent` 改为 `true`，默认谷歌服务打开即可翻译；设置中取消勾选并保存后写入 `translate_consent=false`，读取保持关闭、入口禁用并提示原因；缺少该键的旧设置文件按开启处理。设置界面隐私确认说明更新为「默认开启；取消勾选后翻译入口禁用。文字会发送至所选翻译服务。」。
- **常驻对照面板**：编辑卡片进入编辑视图后始终显示译文面板（`N25` 底、`BORDER` 描边），不再依赖翻译状态：
  - 空闲：标题「译文 · {服务}」、占位说明与「开始翻译」按钮（`Action::Translate`）；
  - 翻译中：「译文 · 正在翻译…」与「取消翻译」；
  - 完成：「译文 · {服务} → {目标语言}」，带行号的逐行原文（小字次色）+ 译文（主色），「复制译文」「重新翻译」；
  - 失败：「翻译失败」、归类原因与「重新翻译」（`Action::Retranslate`），编辑区原文与历史、剪贴板保持不变；反馈横幅只提示原因（§12.4 起去掉了横幅上的重试动作）。
- **布局**：卡片内容宽度 ≥ 600 逻辑像素时原文编辑器与译文面板左右并排（各约一半宽，默认 720 窗口内容宽约 664 即并排）；更窄（如 420 最小窗口）时上下堆叠，译文面板限高并在面板内滚动，低高度时保证编辑器仍保留约 40px 可编辑空间；并排半栏宽度不足 320 时面板标题与按钮分行避免重叠。
- **测试**：新增 `translation_pane_is_visible_before_translation_and_default_button_is_enabled`（默认谷歌+默认确认、按钮可点、空闲面板可见、点「开始翻译」后原文与译文同时可见）、`translation_pane_remains_visible_in_narrow_window`，并扩充失败重试用例断言失败态仍有面板与「重新翻译」。配置测试新增 `translate_consent_defaults_on_and_explicit_off_is_respected` 等。

### 12.4 体验修复：去除重复按钮，改为整行对齐的双语对照表（2027-01-01 当日追加）

用户试用后反馈「功能键重复，文字对比效果太差」。§12.3 的常驻面板虽已可见，但操作栏与面板各有一个翻译/取消入口，失败横幅与面板各有一个重试入口；翻译完成后仅在右半栏里把小字原文叠在大字译文上方，左右两栏各自换行与滚动，同一行难以对上。本次调整如下：

- **入口唯一**：操作栏移除「翻译/取消翻译」按钮；翻译入口只保留在编辑卡片的译文面板与对照视图里（「开始翻译」「重新翻译」「取消翻译」「复制译文」「编辑原文」）。「开始翻译」在服务关闭、隐私确认关闭、百度缺 AppID 或密钥、文本为空/纯空白时禁用并在悬停说明给出缺失项。失败横幅只提示原因并可关闭，不再带「重试翻译」动作（`AlertAction::RetryTranslate` 与对应反馈动作已移除），重试只走面板「重新翻译」。操作栏「复制全部」只复制原文，「复制译文」只复制译文，二者功能不同且标签不同。
- **对照视图**：`TranslateState::Ready` 时编辑卡片改为整宽「翻译对照」：顶部标题「翻译对照」+ 服务/目标语言副说明，按钮「编辑原文」（`Action::EditOriginal`，作废翻译回到空闲编辑，结果仍在缓存）、「复制译文」「重新翻译」；下方表头「原文」「译文」两列等宽，逐行按同一行号上下对齐、两列同字号同色阶、行间细分隔/留白、空行留白对齐；整张表在一个滚动区内一起滚动，左右不会错位。卡片宽度很窄（< 约 500）时每行改为原文在上、译文在下成对显示。`Idle`/`Translating`/`Failed` 仍走原文编辑器 + 译文面板布局（内容宽 ≥ 600 左右并排，否则上下堆叠）；上下堆叠且高度常规时编辑器保留至少约 40px，高度不足以同时容纳两者时（420×360 最小窗口卡片区约 64px）译文面板以单行紧凑表头保留唯一按钮、编辑器让位不绘制，避免按钮被裁切或内容溢出边框。
- **测试与验证**：更新主程序界面测试为「开始翻译/翻译对照/原文/译文/编辑原文/重新翻译」新契约；新增纯默认设置下按钮可用的用例、默认窗口并排/窄窗口可见用例与失败态单重试入口断言；`cargo fmt --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、工作区全量测试通过后重建正式版并启动。

### 12.5 入口上移与占位清理（2027-01-01 当日追加）

用户最终决定把翻译入口收回顶部操作栏第二位，并移除空闲占位面板与重复按钮。本节取代 §12.3 的「常驻对照面板」（含空闲占位说明、「开始翻译」按钮与面板内「重新翻译」）、§12.4 的「翻译入口只保留在译文面板与对照视图」（含对照视图内的「重新翻译」）、旧环节 8 中「操作栏在『复制全部』旁常驻『翻译』按钮」及旧 §6 的译文区按钮布局等描述；其余状态流转、分段缓存与失败文案不变。

- **顶部唯一翻译入口**：操作栏常用动作顺序为「截图识别」「翻译」「复制全部」「文字工具」；「翻译」为第二个按钮，使用与旧「选择图片…」相同的次级（secondary）样式并替换掉它。顶部操作栏与空状态的「选择图片…」按钮都已移除，图片输入只保留拖入；空状态仍保留截图按钮、「拖入图片，或框选屏幕文字」提示与「在此粘贴或编辑文字」入口。按钮按翻译状态切换文案：空闲「翻译」、翻译中「取消翻译」、失败或完成后「重新翻译」，是唯一的翻译、取消与重试入口。禁用条件不变（非 Windows、翻译服务为关闭、隐私确认关闭、百度缺 AppID 或密钥、文本为空或纯空白），禁用时在悬停说明写出原因或缺失项；翻译中的「取消翻译」始终可点，用于取消在途请求。
- **空闲不再绘制占位面板**：`Idle` 时编辑卡片只显示整宽的原文编辑器，不绘制译文占位面板、占位说明或「开始翻译」按钮；编辑器仍是输入文字的唯一入口，顶部「翻译」按钮随文本状态启用。
- **翻译中 / 失败为只读面板**：`Translating` 显示「译文 · 正在翻译…」，`Failed` 显示「翻译失败」与归类原因；两种情况下面板都不带任何按钮，失败横幅仍只提示原因、可关闭。布局沿用内容宽 ≥ 600 时编辑器与面板并排，更窄时上下堆叠、编辑器保底约 64px，面板按剩余高度限高并在内部滚动；面板可用高度不足 40px 时不绘制（编辑器独占），40–72px 时只显示单行紧凑状态（失败态同排显示「翻译失败」标签、不显示正文），≥72px 才显示完整标题与归类原因正文，确保不溢出边框。
- **完成后对照表只留两个按钮**：`Ready` 的整宽「翻译对照」视图工具栏只保留「编辑原文」「复制译文」；「重新翻译」不再放在对照表内，重试统一由顶部按钮承担（完成后顶部按钮即显示「重新翻译」）。表头「原文」「译文」逐行对齐、窄宽度上下成对显示与「编辑原文」作废译文回空闲编辑的规则不变。
- **空状态**：不再显示「选择图片…」按钮；保留「截图识别」、拖入提示与「在此粘贴或编辑文字」入口。
- **同步**：`UI_DESIGN.md` 的常用入口、编辑卡片与文案表已按本节更新；界面测试中断言空闲常驻面板、面板内「开始翻译」/「重新翻译」/「取消翻译」按钮的用例需改为顶部按钮状态文案、空闲无占位面板、面板只读无按钮与对照视图仅两个按钮。
