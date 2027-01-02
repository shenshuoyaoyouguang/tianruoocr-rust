# 无灰罩实时桌面框选实施计划

> **给实施代理：** 必须使用 `superpowers:subagent-driven-development`（本次已选择团队实施）逐项实施；可选的单会话技能为 `superpowers:executing-plans`。步骤使用勾选框跟踪。每个任务完成后先做需求符合性审查，再做代码质量审查；通过后才能开始下一任务。

**目标：** 框选时真实桌面保持原色并继续更新，只显示选框，松开鼠标后识别最新选区。

**架构：** 用隐藏控制窗口协调四条窄边框窗口和短期 `WH_MOUSE_LL` 线程。纯状态逻辑保证按钮、滚轮不穿透，取消后吞完已经消费按下所对应的抬起。确认后撤框、卸钩、同步桌面，再仅抓选区；原公开接口不变。

**技术栈：** Rust 2024、`windows = 0.62.2`、Win32 窗口和低级鼠标钩子、GDI 区域抓图、DWM 同步、PowerShell 5.1、C# WinForms 原生验收夹具。

**设计依据：** [无灰罩实时桌面框选设计](../specs/2027-01-02-transparent-selection-design.md)。执行者先读设计和本计划。

## 全局约束

- 所有沟通、文档和新增注释使用中文；代码标识符保持英文。
- 只在 `.worktrees/transparent-selection` 工作副本工作，不覆盖主工作副本的无关图标修改，不撤销其他工作者修改。
- 不创建可见整屏背景，不回放桌面截图，不采用微弱 alpha 整屏蒙层，不依靠透明窗口 `SetCapture` 保证输入。
- 保留 `select_screen_region(parent: isize, cancelled: &Receiver<()>) -> Result<Option<ImageInput>, OcrError>` 和 `capture_virtual_screen`；桌面端旧等待和防重入接口不变。
- 选区最小为 `4 × 4` 个物理像素；取消、通道断开和显示布局变化不提交 OCR。
- 钩子短期、专用线程、移动传递；已消费按下必须消费对应抬起后才卸钩。
- 顺序为任务一及审查 → 任务二及审查 → 整体验收，两个实现任务不同时修改产品代码。
- 不把跳过、编译成功或单元测试成功当成原生交互验收成功。

---

## 文件职责与已有接口

| 文件 | 职责与修改边界 |
|---|---|
| `crates/windows-platform/examples/selection_probe.rs`（新增） | 不加载 OCR，只调用真实公开选择入口；输出状态、图像和结束结果 |
| `tools/smoke/selection-smoke.ps1`（新增） | 编译夹具、启动探针、注入手势、采样和断言、保存证据 |
| `tools/smoke/SelectionFixture.cs`（新增） | 动态真实桌面内容和底层鼠标事件的独立观测者 |
| `crates/windows-platform/src/selection.rs` | 隐藏控制窗口、Esc、消息循环、取消、提交和清理 |
| `crates/windows-platform/src/selection_state.rs`（新增） | 不依赖 Win32 的状态、消费集合、候选选区和纯测试 |
| `crates/windows-platform/src/selection_input.rs`（新增） | 专用钩子线程、回调、消息通知和卸载 |
| `crates/windows-platform/src/selection_outline.rs`（新增） | 四个窄窗口的创建、移动、绘制、隐藏与销毁 |
| `crates/windows-platform/src/capture.rs` | 从已有位图抓图抽出按矩形抓图，公开全屏接口不变 |
| `crates/windows-platform/src/lib.rs` | 挂接内部模块；必要时共享 `ScreenBounds` 坐标辅助逻辑，不改公开签名 |
| `crates/windows-platform/src/geometry.rs` | 保留仍被使用的 `logical_size`；新选区几何可放 `selection_state.rs`，移除不再使用的灰罩专属代码时连同测试删除 |
| `crates/windows-platform/Cargo.toml` | 仅补 Win32 编译实际需要的 feature，不增加外部库 |
| `tools/smoke/desktop-smoke.ps1` | 将旧“可见大浮层”就绪判断改为隐藏控制窗口的 ready 属性；保留原有 OCR 验收 |
| `docs/ui-design/UI_DESIGN.md` | 同步当前框选专节、令牌、布局和流程，清除与本设计冲突的灰罩与截图回放要求；不改历史报告 |

现有 `ImageInput` 可调用 `width()`、`height()`、`stride()`、`bytes()`；像素格式为 BGRA8。`ScreenBounds { origin: Point, width: i32, height: i32 }` 和 `buffer_size()` 已在 `lib.rs`；`capture.rs` 的 `CaptureHandles` 已负责释放 GDI 资源。原 `selection.rs` 使用 `capture_with_bitmap`、整屏窗口、`SetCapture` 和截图回放；任务二应消除这些框选依赖，不修改其他抓图调用者。

## 证据准备

- [ ] 从工作副本根运行 `git rev-parse --show-toplevel`、`git rev-parse --git-dir` 和 `git status --short`，保存输出，确认根为本副本，Git 目录指向 `.git/worktrees/transparent-selection`。先阅读任何下级 `AGENTS.md`。
- [ ] 执行 `omo-agent-toolkit ulw-loop status --json`。有 `currentAttemptDir` 就使用其中的 `selection` 子目录；命令不可用或没有活动轮次就使用 `.omo/evidence/transparent-selection`。下文 `$EvidenceDir` 指这个绝对位置；保存工具不可用的真实输出。
- [ ] 每次运行创建独立 `red`、`green`、`workspace`、`ocr` 子目录。记录所测 `git rev-parse HEAD` 和 `git diff --stat`。既有报告不能替代本次实际运行。

PowerShell 命令记录真实退出码，失败后再抛错；不要让 `Tee-Object` 的成功遮盖被测程序失败：

```powershell
& cargo test -p tianruo-windows-platform --locked 2>&1 |
    Tee-Object -FilePath (Join-Path $EvidenceDir 'platform-tests.txt')
$code = $LASTEXITCODE
Set-Content -LiteralPath (Join-Path $EvidenceDir 'platform-tests.exit.txt') -Value $code -Encoding UTF8
if ($code -ne 0) { throw "平台测试失败：$code" }
```

### Task 1：先建立独立原生验收，并记录旧实现失败

**拥有文件：** 新增 `crates/windows-platform/examples/selection_probe.rs`、`tools/smoke/selection-smoke.ps1`、`tools/smoke/SelectionFixture.cs`。本任务不修改产品源码、不修改旧 `desktop-smoke.ps1`。

**消费接口：** 现有 `set_per_monitor_v2_dpi_awareness()`、`select_screen_region(parent, &Receiver)` 和 `ImageInput` 访问器。

**产出接口：**

```text
selection_probe.exe --out-dir <绝对目录> --cancel-file <绝对文件> --disconnect-file <绝对文件>
selection-smoke.ps1 -Probe <探针exe> -OutDir <绝对目录> [-Baseline]
SelectionFixture.exe --out-dir <绝对目录>
```

探针退出码：`0` 表示正常返回（成功选择或正常取消），`1` 表示平台错误；其 `result.json` 的 `status` 必须为 `selected`、`cancelled` 或 `error`。脚本退出码：所有断言通过为 `0`，任意失败为 `1`；`-Baseline` 仅允许旧可见窗口作为就绪来源，不更改任何像素和输入断言，也不把失败改为退出成功。

- [ ] **步骤 1：先写自动断言与场景列表。** 脚本从一开始就比较真实观测，结果中保存每条断言的 `name`、`expected`、`actual`、`passed` 和相关文件名。所有场景都实际跑，即使第一条失败也在清理后继续；最终统一返回失败。

```powershell
param(
    [Parameter(Mandatory = $true)][string]$Probe,
    [Parameter(Mandatory = $true)][string]$OutDir,
    [switch]$Baseline
)
$ErrorActionPreference = 'Stop'
$script:Checks = New-Object System.Collections.ArrayList
function Check([string]$Name, $Expected, $Actual, [bool]$Passed) {
    [void]$script:Checks.Add([ordered]@{
        name = $Name; expected = $Expected; actual = $Actual; passed = $Passed
    })
}
function Same-Rgb($A, $B) {
    return $A.R -eq $B.R -and $A.G -eq $B.G -and $A.B -eq $B.B
}
$scenarios = @('forward', 'reverse', 'escape', 'right', 'channel',
    'disconnect', 'escape-held', 'right-held', 'channel-held',
    'buttons-wheel', 'tiny', 'minimum')
```

固定每轮拖动相对夹具客户区的端点为 `(80,80)` 与 `(400,280)`；反向交换两端。静态采样点为 `(40,40)` 和 `(460,340)`，避开边框和鼠标；动态标记位于选区内部 `(120,120,120,80)`。`tiny` 使用 `3 × 40`，`minimum` 使用 `4 × 4`。通过 `ClientToScreen` 转成真实物理坐标，不能假定窗口标题栏高度。夹具固定客户区至少 `520 × 380`，可配置位置以适应实际可用屏幕。

- [ ] **步骤 2：写独立 C# 夹具。** 使用系统 .NET Framework 的 `csc.exe` 编译 WinForms，不加第三方依赖。夹具启动后输出 `fixture.json`（进程、句柄、客户区屏幕坐标、采样点），每 80 毫秒切换动态矩形的纯红/纯蓝色并写 `frames.jsonl`；背景保持 `Color.FromArgb(37, 83, 129)`。使用 `WM_PAINT` 双缓冲画面，`OnPaint` 中绘制与 `frames.jsonl` 相同的帧号和颜色。鼠标移动、左右中/X 键按下抬起、双击、垂直/水平滚轮均逐条保存 `events.jsonl`，字段含序号、UTC 时间、消息、坐标和帧号；每条立即刷新，避免被杀后证据丢失。不要使用 `Capture = true`，这样底层事件观测保持独立。

核心窗口消息观测代码如下；类中 `_events` 是以 UTF-8 打开的 `StreamWriter`，`_frame` 为计时器每次递增的 `int`：

```csharp
protected override void WndProc(ref Message m)
{
    int id = m.Msg;
    if (id >= 0x0200 && id <= 0x020E)
    {
        _events.WriteLine("{\"utc\":\"" + DateTime.UtcNow.ToString("O") +
            "\",\"message\":" + id + ",\"frame\":" + _frame +
            ",\"lParam\":" + m.LParam.ToInt64() + "}");
        _events.Flush();
    }
    base.WndProc(ref m);
}
```

增加一个不进入选区的“下一帧固定为绿色”控制：脚本写 `final-frame.request` 后，夹具定时器把动态矩形变为 `Color.FromArgb(0, 255, 0)`，停止切色，完成绘制并写 `final-frame.ready`。脚本等文件出现、桌面采样确为绿色后才松开左键。此处冻结的仅是夹具最终标记，用于证明返回的是松开时最新内容，而非开始时旧截图。

- [ ] **步骤 3：写探针并生成原始图像。** 非 Windows `main` 明确返回错误；Windows 先启用物理像素感知，创建属于探针自己的隐藏宿主窗口，把其句柄传入原入口。隐藏宿主类使用 `TianruoSelectionProbeOwner`，通过 `GetModuleHandleW(None)` 取得实例，`RegisterClassW` 加 `DefWindowProcW`，`CreateWindowExW` 不带 `WS_VISIBLE`，结束后 `DestroyWindow`。不要依赖桌面程序或 OCR 模型。

探针独立监控线程检查传入的取消文件：存在 `cancel-file` 就 `tx.send(())`；存在 `disconnect-file` 就退出并丢弃发送端；`AtomicBool` 使正常结束后监控线程及时退出并 `join`。未取消时发送端必须一直存活。同步调用现有选择入口，结果为 `Some` 时保存 `image.bgra` 和 `image.ppm`，取消时不生成图像，所有结果都生成 `result.json`（含开始结束 UTC、状态、宽、高、行长、像素格式、错误文本）。

PPM 写出函数可直接使用：

```rust
fn write_ppm(path: &std::path::Path, image: &tianruo_core::ImageInput)
    -> std::io::Result<()>
{
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    write!(file, "P6\n{} {}\n255\n", image.width(), image.height())?;
    for row in image.bytes().chunks_exact(image.stride()) {
        for pixel in row[..image.width() as usize * 4].chunks_exact(4) {
            file.write_all(&[pixel[2], pixel[1], pixel[0]])?;
        }
    }
    Ok(())
}
```

JSON 字符串至少转义反斜线、双引号和控制字符，可用标准库字符遍历实现；不要为示例给产品添加序列化依赖。探针所需 `GetModuleHandleW` 若当前 Windows feature 不可用，使用 `HINSTANCE::default()` 注册当前进程窗口类，不在本任务改 Cargo 配置。

- [ ] **步骤 4：把独立脚本接到真实桌面。** 使用 C# 内联 P/Invoke 提供 `EnumWindows`、`GetWindowThreadProcessId`、`GetClassNameW`、`IsWindowVisible`、`GetPropW`、`GetClientRect`、`ClientToScreen`、`SetCursorPos`、`SendInput` 和 `GetSystemMetrics`。`SendInput` 结构体采用指针宽度正确的 `INPUT` 联合体；每次检查返回注入数量。按进程号枚举隐藏的 `TianruoScreenSelection`：`GetPropW(hwnd, "TianruoSelectionReady") == (IntPtr)1` 才是新实现就绪；仅 `-Baseline` 可接受旧同类可见窗口。等待超过 8 秒记录失败并保存进程和窗口清单，不能假装就绪。

屏幕像素通过 `Graphics.CopyFromScreen` 复制到 `Bitmap`，保存 BMP 并调用 `GetPixel` 比较，鼠标移到采样范围外。启动前记录静态点 RGB，拖动期间每 100 毫秒采 8 次；全部静态点 RGB 必须逐通道相同，动态点至少出现两种颜色。不要对整张屏幕做模糊相似度比较。

```powershell
Add-Type -AssemblyName System.Drawing
function Read-Pixel([int]$X, [int]$Y) {
    $bmp = New-Object System.Drawing.Bitmap 1, 1
    $graphics = [System.Drawing.Graphics]::FromImage($bmp)
    try {
        $graphics.CopyFromScreen($X, $Y, 0, 0, $bmp.Size)
        return $bmp.GetPixel(0, 0)
    } finally {
        $graphics.Dispose()
        $bmp.Dispose()
    }
}
```

脚本对每个场景启动新探针、等就绪、注入手势、保存拖动中截图、等待结果，并在 `finally` 释放所有脚本注入且仍按着的键、停止本场景进程。禁止杀其他进程或改变显示设置。必须在解锁的交互式 Windows 桌面运行；会话不可交互时明确返回失败并记录原因。

- [ ] **步骤 5：实现每个场景的真实通过条件。** 不能只验证探针退出。

| 场景 | 注入动作 | 通过的二值观察与证据 |
|---|---|---|
| `forward` / `reverse` | 左按、拖动、采样、请求绿色最终帧、左抬 | `selected`，均为 `320 × 200`；静态 RGB 全等，动态至少两色；BGRA 中动态标记全绿、alpha 255，四周没有边框色；存原始图和事件 |
| `escape` / `right` / `channel` / `disconnect` | 就绪后 Esc 完整按抬 / 右按抬 / 建取消文件 / 建断开文件 | `cancelled`，没有图像文件；夹具没有按钮事件；存结果和事件 |
| `escape-held` / `right-held` / `channel-held` | 拖动时取消，左键保持 300 毫秒，先截图，再左抬；右键场景还保持右键至左键之后再抬 | 取消后 100 毫秒内边框消失，探针在所欠抬起前未退出，全部抬起后退出；底层无孤立抬起；结果为 `cancelled` |
| `buttons-wheel` | 拖动时中按抬、X1/X2 按抬、垂直/水平滚轮各正负一次，然后完成选择 | 夹具无按钮和滚轮消息；移动仍到达；选区有效 |
| `tiny` / `minimum` | 拖 `3 × 40` / `4 × 4` | 前者 `cancelled`，后者 `selected` 且图宽高恰好为 4 |
| 每个场景的恢复检查 | 探针退出后点击夹具点击区一次 | 事件增加恰好一次左按和左抬，证明输入恢复；恢复事件单独标记，不算穿透 |

边框消失既枚举所有 `TianruoSelectionOutline` 的可见性，也采样原边框经过的静态点 RGB；不得只依赖内部状态文本。边框色可读取现实现的品牌色，但无边框图像检查应比较夹具已知内容，避免只排除一种颜色而漏掉旧灰罩。

- [ ] **步骤 6：编译并实际运行旧实现。**

```powershell
cargo build -p tianruo-windows-platform --example selection_probe --locked
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools/smoke/selection-smoke.ps1 `
    -Probe target/debug/examples/selection_probe.exe `
    -OutDir (Join-Path $EvidenceDir 'red') -Baseline
```

预期：构建退出 `0`；脚本退出 `1`，至少 `static-rgb-unchanged` 与 `dynamic-keeps-updating` 失败，证据包含拖动中 BMP、逐次 RGB、夹具帧记录和实际选区结果。退出失败必须确实来自观测断言，不能来自探针编译或就绪失败。若旧实现意外全部通过，先修复测试覆盖或重新确认旧基线，不能继续宣称已取得失败证据。

- [ ] **步骤 7：审查并提交任务一。** 审查者检查注入结构大小、采样点、进程就绪、真实失败、清理和尾部抬起观测，允许本任务有明确的预期失败。运行 `cargo fmt --all -- --check` 与 `cargo clippy -p tianruo-windows-platform --all-targets --locked -- -D warnings` 保存输出；只提交拥有文件。

```powershell
git add crates/windows-platform/examples/selection_probe.rs tools/smoke/selection-smoke.ps1 tools/smoke/SelectionFixture.cs
git commit -m "test(windows): 添加独立框选原生验收"
```

### Task 2：实现无背景选择器与区域抓图，使同一验收通过

**拥有文件：** `selection.rs`、新增 `selection_state.rs`、`selection_input.rs`、`selection_outline.rs`、`capture.rs`、`lib.rs`，必要的 `geometry.rs` 和 `Cargo.toml`，以及 `tools/smoke/desktop-smoke.ps1`、`docs/ui-design/UI_DESIGN.md`。不改任务一的断言来迁就产品错误；若测试本身有证据充分的缺陷，单独说明并重跑旧基线确认仍能抓住原问题。

**消费接口：** 任务一的探针、脚本和夹具；现有 `ScreenBounds`、`CaptureHandles`、`ImageInput`。

**产出接口：** 公开入口不变；新内部模块的边界如下，所有 `Result` 的错误类型均为 `OcrError`：

```rust
// selection_state.rs：类型和方法不依赖 Windows。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase { Arming, Ready, Dragging, Draining, Finished }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Button { Left, Right, Middle, X1, X2 }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input { Move(Point), Down(Button, Point), Up(Button, Point), Wheel, Cancel }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectionRect { pub origin: Point, pub width: u32, pub height: u32 }
pub(crate) struct Decision { pub consume: bool, pub redraw: bool, pub hide: bool }
pub(crate) struct SelectionState {
    phase: Phase,
    bounds: ScreenBounds,
    initially_held: u8,
    consumed: u8,
    anchor: Option<Point>,
    pointer: Point,
    candidate: Option<SelectionRect>,
    cancelled: bool,
}
impl SelectionState {
    pub(crate) fn new(bounds: ScreenBounds, initially_held: u8) -> Self;
    pub(crate) fn phase(&self) -> Phase;
    pub(crate) fn step(&mut self, input: Input) -> Decision;
    pub(crate) fn outline(&self) -> Option<SelectionRect>;
    pub(crate) fn result(&self) -> Option<SelectionRect>;
}
pub(crate) fn selection_rect(bounds: ScreenBounds, a: Point, b: Point)
    -> Option<SelectionRect>;

// selection_input.rs：输入状态在线程内，给控制窗口发通知。
pub(super) struct MouseSession {
    thread_id: u32,
    updates: std::sync::mpsc::Receiver<SelectionUpdate>,
    worker: Option<std::thread::JoinHandle<Result<Option<SelectionRect>, OcrError>>>,
}
impl MouseSession {
    pub(super) fn start(notify: HWND, bounds: ScreenBounds) -> Result<Self, OcrError>;
    pub(super) fn cancel(&self) -> Result<(), OcrError>;
    pub(super) fn drain_updates(&self) -> Vec<SelectionUpdate>;
    pub(super) fn join(self) -> Result<Option<SelectionRect>, OcrError>;
}
pub(super) struct SelectionUpdate {
    pub(super) phase: Phase,
    pub(super) outline: Option<SelectionRect>,
}

// selection_outline.rs：四条边框资源，内部保存四个 HWND。
pub(super) struct SelectionOutline {
    windows: [HWND; 4],
    brush: HBRUSH,
}
impl SelectionOutline {
    pub(super) fn new(instance: HINSTANCE) -> Result<Self, OcrError>;
    pub(super) fn update(&mut self, rect: SelectionRect) -> Result<(), OcrError>;
    pub(super) fn hide(&mut self);
}

// capture.rs：只给当前平台模块使用。
pub(super) fn capture_region(origin: Point, width: u32, height: u32)
    -> Result<ImageInput, OcrError>;
pub(super) fn virtual_screen_bounds() -> Result<ScreenBounds, OcrError>;
```

以上是模块字段和方法签名约定，执行者须按后续步骤写出各方法体。状态模块导入 `super::ScreenBounds` 和 `tianruo_core::Point`；Win32 模块从 `windows::Win32::Foundation` 导入句柄类型，从 `windows::Win32::Graphics::Gdi` 导入 `HBRUSH`。每个资源类实现清理；`MouseSession` 正常流程显式 `join`，`Drop` 作为取消后排空并等待的兜底。消息线程退出后才能释放回调使用的存储。

- [ ] **步骤 1：先写会失败的纯坐标和状态测试。** 在 `lib.rs` 用 `#[cfg(any(windows, test))] mod selection_state;` 挂接，使普通测试也覆盖纯逻辑；需要相等比较时给内部 `ScreenBounds` 或测试输入补合适派生，不更改公开 API。下面测试名称与断言必须存在：

```rust
#[test]
fn reverse_drag_with_negative_origin_has_physical_coordinates() {
    let bounds = ScreenBounds { origin: Point { x: -1920, y: -200 }, width: 3840, height: 1280 };
    let rect = selection_rect(bounds, Point { x: 100, y: 80 }, Point { x: -200, y: -100 }).unwrap();
    assert_eq!(rect.origin, Point { x: -200, y: -100 });
    assert_eq!((rect.width, rect.height), (300, 180));
}
#[test]
fn three_pixels_cancel_but_four_pixels_select() {
    let bounds = ScreenBounds { origin: Point::default(), width: 800, height: 600 };
    assert!(selection_rect(bounds, Point::default(), Point { x: 3, y: 40 }).is_none());
    let rect = selection_rect(bounds, Point::default(), Point { x: 4, y: 4 }).unwrap();
    assert_eq!((rect.width, rect.height), (4, 4));
}
#[test]
fn cancellation_hides_now_and_consumes_the_owed_release() {
    let bounds = ScreenBounds { origin: Point::default(), width: 800, height: 600 };
    let mut state = SelectionState::new(bounds, 0);
    assert!(state.step(Input::Down(Button::Left, Point { x: 20, y: 20 })).consume);
    assert!(!state.step(Input::Move(Point { x: 80, y: 60 })).consume);
    assert!(state.step(Input::Cancel).hide);
    assert_eq!(state.phase(), Phase::Draining);
    assert!(state.result().is_none());
    assert!(state.step(Input::Up(Button::Left, Point { x: 80, y: 60 })).consume);
    assert_eq!(state.phase(), Phase::Finished);
    assert!(state.result().is_none());
}
```

另加具体测试：`out_of_bounds_endpoints_clamp_before_normalizing`（`(-5000,-5000)` 到 `(5000,5000)` 夹成整个给定屏幕）；`extreme_coordinates_do_not_overflow`（`i32::MIN/MAX`，检查不崩溃与夹取结果）；`initially_held_release_is_forwarded_before_ready`（初始左键位为 1，第一次左抬传递、之后才允许新的左按）；`right_cancel_drains_both_left_and_right`（左拖时右按，先左抬仍未结束，右抬后结束）；`wheel_and_extra_buttons_are_swallowed`（五种键分别检查按抬，两个方向滚轮消费，移动传递）；`cancel_after_candidate_clears_result`（候选已产生而另一个已消费键仍按着时取消，最终无结果）；`minimum_selection_is_same_in_reverse`。每个测试写明确输入序列和最终 `Phase`、`consume`、`result` 断言。

- [ ] **步骤 2：运行聚焦测试确认失败原因。**

```powershell
cargo test -p tianruo-windows-platform --locked selection_state -- --nocapture
```

预期第一次因模块或逻辑未实现而失败；保存为 `green/state-red.txt`，明确它是本轮纯逻辑的测试先行记录，不与任务一旧产品原生失败混淆。

- [ ] **步骤 3：实现纯状态与矩形计算。** 按设计的五状态表实现。位集合的五位依次映射左、右、中、X1、X2；移动始终 `consume = false`，消费下来的按键抬起始终 `true`。`Cancel` 清空候选并发出 `hide`；欠账为空才进入 `Finished`。旧按键集合的抬起传递，`Arming` 期间不产生选区。有效左抬生成候选后进入排空流程，其他键不能把候选变成新的选区。

矩形计算采用明确的宽整数范围：

```rust
let left = i64::from(bounds.origin.x);
let top = i64::from(bounds.origin.y);
let right = left + i64::from(bounds.width);
let bottom = top + i64::from(bounds.height);
let ax = i64::from(a.x).clamp(left, right);
let ay = i64::from(a.y).clamp(top, bottom);
let bx = i64::from(b.x).clamp(left, right);
let by = i64::from(b.y).clamp(top, bottom);
let width = u32::try_from((ax - bx).abs()).ok()?;
let height = u32::try_from((ay - by).abs()).ok()?;
if width < 4 || height < 4 { return None; }
Some(SelectionRect {
    origin: Point { x: i32::try_from(ax.min(bx)).ok()?, y: i32::try_from(ay.min(by)).ok()? },
    width,
    height,
})
```

进入上述代码前，屏幕宽高非正数直接 `None`。显示临时小矩形时可独立计算未达最小值的轮廓，`result` 仍按至少 4 像素判定，不让大小门槛阻止拖动早期的边框更新。

- [ ] **步骤 4：实现专用钩子线程并跑状态测试。** `SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0)` 必须在线程自身消息循环建立后调用。用线程局部 `RefCell<Option<...>>` 保存状态和控制窗口，回调签名为：

```rust
unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
```

`code < 0` 直接 `CallNextHookEx`；其余读取 `MSLLHOOKSTRUCT.pt`，把 `WM_MOUSEMOVE`、五键按抬、双击和双向滚轮映射为 `Input`，同步返回消费决定。X 键由 `mouseData` 高字取得；不筛掉注入标志。通过 `PostMessageW` 通知控制窗口读取最新状态，回调里不做 GDI 操作。通知失败进入取消排空，避免无人管理的钩子。

线程开始后用就绪通道把安装成功或明确错误发给调用者；取消通过专用 `WM_APP` 线程消息，线程有独立循环，不依赖主线程一边 `join` 一边继续泵消息。只有 `Finished` 才 `UnhookWindowsHookEx` 并退出。正常取消不设置固定卸钩超时。清理线程局部存储之前先卸钩。运行步骤 2，预期全部纯状态测试通过并保存输出。

- [ ] **步骤 5：实现四条窄边框并删除整屏回放。** 控制窗口保持 `TianruoScreenSelection` 类，但不显示、不设前台。四边窗口的扩展样式和绘制按设计文档；上/下各 `width × 2`，左/右各 `2 × max(height - 4, 0)`，全部在矩形内部，四像素选区仍有效。内部连续拖动只移动这四个窄窗口。`WM_NCHITTEST` 返回 `HTTRANSPARENT`，`WM_MOUSEACTIVATE` 返回 `MA_NOACTIVATE`；`WM_PAINT` 用 `FillRect` 填充品牌色，`WM_ERASEBKGND` 返回已处理。资源 `Drop` 销毁所有已创建窗口和画刷。

先注册 Esc 成功，再启动输入；输入准备就绪后 `SetPropW(control, w!("TianruoSelectionReady"), Some(HANDLE(1usize as *mut _)))`，实际参数按 `windows 0.62.2` 绑定签名调整。就绪属性表示可以开始本次新手势；`Arming` 尚有旧键时不能发布就绪。退出时 `RemovePropW`。通道轮询计时器必须检查 `Empty` 以外的两种情况；收到消息或断开都取消。`WM_DISPLAYCHANGE` 立即取消，提交前再比虚拟桌面范围。

删除框选用的 `PaintResources`、灰罩位图、桌面截图源、提示缓存、尺寸标签、放大镜、整屏 `ShowWindow` 和 `SetCapture`。旧 `geometry` 的其他调用者仍需的函数保留，删除失去调用者的灰罩专属部分与相应测试，以工作区 Clippy 检查避免残留死代码。

- [ ] **步骤 6：抽出区域抓图并接上严格提交顺序。** `capture_with_bitmap` 改为读取全屏范围后调用共享 `capture_bounds_with_bitmap(bounds)`；新函数按传入 `bounds` 分配顶部向下 32 位 DIB，`BitBlt` 宽高用区域尺寸，源坐标用 `bounds.origin`。`capture_region` 将传入 `u32` 检查转换成 `i32`，调用同一实现，再复制为 BGRA8 `ImageInput`，alpha 强制 255。`capture_virtual_screen` 继续用整个虚拟桌面，不走截取全屏再裁选区的框选流程。

提交时严格采用以下调用顺序：

```text
收到输入更新 → 若取消/已结束则 hide 四边、移除 ready
若到 Finished → join 钩子线程取得候选
检查取消接收端和屏幕范围 → 无候选则返回 None
销毁四边 → DwmFlush 成功 → capture_region(origin, width, height)
再次检查取消接收端和屏幕范围 → 有取消则丢弃图像返回 None
返回 Some(image)
```

`DwmFlush` 失败返回错误。没有候选的取消流程不抓图。窗口创建、计时器、Esc 注册、属性设置、线程安装、边框移动、抓图任一失败，均走隐藏边框、请求取消、排空已消费键、卸钩和释放资源的共同退出流程；不要用早退跳过资源清理。

- [ ] **步骤 7：调整旧桌面验收的就绪判断。** 将 `Get-OverlayRect` 和“窗口接近屏幕大小”的条件替换为按应用进程号枚举隐藏 `TianruoScreenSelection` 并检查 `TianruoSelectionReady == 1`。成功返回窗口句柄和虚拟屏幕范围，原拖动坐标以真实桌面 fixture 为准，不能继续依赖控制窗口的空矩形。Esc 场景仍要证明主窗口恢复、没有 OCR 提交；原识别、剪贴板、拖入文件和防重入断言保留。更新脚本中对“fullscreen overlay”的说明和失败文案。

同步 `docs/ui-design/UI_DESIGN.md`：§2.4.4 改名为“框选边框”，写清真实桌面持续更新、只绘制四条 2px 边框、无尺寸标签和提示条、松开后撤框并区域抓图；信息架构、组件尺寸表、颜色令牌表、流程 A、缩放说明中对应文字一起更新。删除当前方案对 55% 框选灰罩、全屏截图回贴、框选标签和顶部提示的要求；编辑区识别遮罩、模态遮罩、拖入文件遮罩均保留。历史调查表明确标注为当时记录，其历史事实不改，历史建议若与新设计冲突就加“已由本次框选设计替代”的说明和设计链接，防止把过时建议继续当执行要求。

- [ ] **步骤 8：重跑同一独立原生场景取得全部通过。**

```powershell
cargo test -p tianruo-windows-platform --locked
cargo build -p tianruo-windows-platform --example selection_probe --locked
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools/smoke/selection-smoke.ps1 `
    -Probe target/debug/examples/selection_probe.exe `
    -OutDir (Join-Path $EvidenceDir 'green')
```

预期全部退出 `0`，没有 `SKIP`，所有场景有独立 `checks.json`、`result.json`、夹具事件、采样和截图；成功场景有非空图像。失败则修复后重跑完整独立脚本。另做一次实际拖动目视检查，保存录屏或连续截图证明移动桌面内容可见且只出现四条边，记录机器显示布局与缩放；目视材料不能代替像素断言。

- [ ] **步骤 9：审查并提交任务二。** 检查回调无阻塞、旧按键与本次消费分离、取消尾部抬起、负原点、区域分配大小、所有清理分支和 ready 生命周期；复查任务一断言没有被放宽。只把实际变动的拥有文件暂存，检查暂存差异后提交。

```powershell
git add crates/windows-platform/src/selection.rs crates/windows-platform/src/selection_state.rs crates/windows-platform/src/selection_input.rs crates/windows-platform/src/selection_outline.rs crates/windows-platform/src/capture.rs crates/windows-platform/src/lib.rs tools/smoke/desktop-smoke.ps1 docs/ui-design/UI_DESIGN.md
git diff --cached --stat
git commit -m "fix(windows): 框选只绘制边框并截取最新选区"
```

如 `Cargo.toml` 或 `geometry.rs` 确有必要修改，单独检查后加入本次提交；不存在的文件不得盲目 `git add`。审查结果及修复提交写入证据报告。

## Task 3：整体验收与交付

- [ ] **步骤 1：运行工作区既有检查。** 下列每条分别保存 stdout/stderr 和真实退出码到 `workspace`，不串联隐藏中间失败：

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
python -m unittest discover -s tools
```

预期五条全部退出 `0`。本副本已准备的 ONNX Runtime 为 `1.32.0`，位置是 `.superpowers/runtime/onnxruntime-win-x64-1.32.0/lib/onnxruntime.dll`，主代理已核对仓库锁定哈希；执行者仍需在本次证据里保存实际文件存在与版本、哈希校验结果，然后为本会话配置：

```powershell
$env:ORT_DYLIB_PATH = Join-Path (Get-Location) '.superpowers/runtime/onnxruntime-win-x64-1.32.0/lib/onnxruntime.dll'
```

测试失败时不改断言来绕开。文件不存在时按 `tools/ci/onnxruntime.lock.json` 与 `tools/ci/setup-onnxruntime.ps1` 的校验流程准备，不把下载的二进制加入 Git。当前桌面为单屏 `3440 × 1440`，执行者记录当次真实缩放与布局，不把这份计划里的机器描述当测试结果。

- [ ] **步骤 2：运行原 OCR 桌面验收。** 优先使用既有有效配置；模型默认位置为 `$env:USERPROFILE/.paddlex/official_models`，测试图为 `apps/desktop/tests/fixtures/ocr_sample.png`。实际目录不同则在本次命令里填写真实值并写入证据，不能凭报告推断模型存在。

```powershell
$models = Join-Path $env:USERPROFILE '.paddlex/official_models'
$fixture = Join-Path (Get-Location) 'apps/desktop/tests/fixtures/ocr_sample.png'
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools/smoke/desktop-smoke.ps1 `
    -Exe target/release/tianruo-desktop.exe -ModelsDir $models -Fixture $fixture `
    -OutDir (Join-Path $EvidenceDir 'ocr')
```

预期退出 `0`，原 OCR 样例文本正确，热键框选、Esc 和返回后的恢复流程通过。若该脚本因当前屏幕布局把选择场景标为 `SKIP`，独立原生验收仍必须实际通过；这项旧脚本的限制如实记录，不能称其选择场景已通过。

- [ ] **步骤 3：写证据索引并检查非空。** 在证据根写中文 `report.md`，每一成功标准写“场景、完整调用、通过或失败的二值观察、证据相对位置、所测提交”。至少列出：旧灰罩失败、新静态 RGB、新动态更新、最新无边框图像、正反拖动、四像素边界、Esc/右键/通道/断开取消、保持按下时取消、所有按钮/滚轮不穿透、正常点击恢复、纯坐标状态测试、五条工作区命令、原 OCR 桌面验收。枚举引用文件并检查都存在且非空；只对真实完成的项写通过。

- [ ] **步骤 4：最终核对改动范围。** 运行 `git status --short` 与 `git log -3 --oneline`，检查没有模型、运行库、无关图标或密钥进入提交。主代理取得两个任务的审查结论及证据报告后再向用户报告完成。
