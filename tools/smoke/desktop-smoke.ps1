#requires -Version 5.1
<#
.SYNOPSIS
    End-to-end desktop smoke test for tianruo-desktop on a real, interactive Windows desktop.

.DESCRIPTION
    Exercises the parts of the app that headless tests cannot reach:
      1. startup with a missing model directory -> clear error, actions disabled;
      2. startup with official PP-OCRv6 small models -> engine ready;
      3. OLE drag-and-drop of a PNG onto the window -> OCR text in the editor,
         "copy all" -> clipboard matches;
      4. 全局快捷键 Ctrl+Shift+F4 -> 透明框选就绪 -> Esc 取消；
      5. selection drag over a known image on the desktop -> cropped OCR text;
      6. closing the window keeps the process alive in the tray.

    It must run inside an unlocked, interactive desktop session (the CI runner
    must not be a Windows service / session 0). The selection test assumes a
    single monitor at 100% scaling; on anything else it is reported as SKIP.
    Tray menu interaction, IME behaviour and mixed-DPI multi-monitor capture
    are not covered here (see README / CI workflow notes).

.PARAMETER Exe
    Path to a release build of tianruo-desktop.exe.
.PARAMETER ModelsDir
    Directory containing PP-OCRv6_small_det_onnx and PP-OCRv6_small_rec_onnx
    (tools/ci/fetch-paddlex-models.ps1 installs them).
.PARAMETER Fixture
    PNG with known text: apps/desktop/tests/fixtures/ocr_sample.png.
.PARAMETER OutDir
    Where local diagnostics and UIA dumps are written. CI uploads only summary.txt.
#>
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$ModelsDir,
    [Parameter(Mandatory = $true)][string]$Fixture,
    [string]$OutDir = (Join-Path $env:TEMP "tianruo-desktop-smoke")
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)

$Exe = (Resolve-Path -LiteralPath $Exe).Path
$ModelsDir = (Resolve-Path -LiteralPath $ModelsDir).Path
$Fixture = (Resolve-Path -LiteralPath $Fixture).Path
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$SummaryFile = Join-Path $OutDir "summary.txt"
Set-Content -LiteralPath $SummaryFile -Value "" -NoNewline -Encoding UTF8
$LogFile = Join-Path $OutDir "smoke.log"
Set-Content -LiteralPath $LogFile -Value "" -Encoding UTF8

# Text that tools/smoke fixture is known to OCR to (see committed_fixture_matches_expected_text).
$ExpectedText = "天若 OCR 测试样例 2026`n第二行：实机验收 ABC 123"

function Say([string]$Message) {
    $line = "[{0}] {1}" -f (Get-Date -Format "HH:mm:ss.fff"), $Message
    Add-Content -LiteralPath $LogFile -Value $line -Encoding UTF8
}

$script:Passed = 0
$script:Failed = 0
$script:Skipped = 0

function Record([string]$Status, [string]$Name, [string]$Detail) {
    # Details may contain clipboard text, OCR results or local paths.
    $summary = "$Status $Name"
    Write-Output $summary
    Add-Content -LiteralPath $SummaryFile -Value $summary -Encoding UTF8
    switch ($Status) {
        "PASS" { $script:Passed++ }
        "FAIL" { $script:Failed++ }
        "SKIP" { $script:Skipped++ }
    }
    Say ("{0} {1} - {2}" -f $Status, $Name, $Detail)
}

function Normalize([string]$Text) {
    if ($null -eq $Text) { return "" }
    return (($Text -replace "`r`n", "`n") -replace "`r", "`n").Trim()
}

# ---------------------------------------------------------------- native helpers
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public class TW {
  public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc cb, IntPtr lParam);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int max);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, StringBuilder name, int max);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr GetProp(IntPtr hWnd, string name);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wp, IntPtr lp);
  public static IntPtr FindWindow(string titlePart, uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      var sb = new StringBuilder(256); GetWindowText(h, sb, 256);
      if (sb.ToString().Contains(titlePart)) {
        uint p; GetWindowThreadProcessId(h, out p);
        if (pid == 0 || p == pid) { found = h; return false; }
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  public static bool FindCovering(uint pid, int minW, int minH, out RECT found) {
    RECT f = new RECT(); bool ok = false;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p != pid || !IsWindowVisible(h)) return true;
      RECT r; GetWindowRect(h, out r);
      if (r.Right - r.Left >= minW && r.Bottom - r.Top >= minH) { f = r; ok = true; return false; }
      return true;
    }, IntPtr.Zero);
    found = f; return ok;
  }
  public static IntPtr FindSelection(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p != pid) return true;
      var name = new StringBuilder(256); GetClassName(h, name, 256);
      if (name.ToString() == "TianruoScreenSelection" && GetProp(h, "TianruoSelectionReady") == new IntPtr(1)) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  public static bool RectOfVisible(uint pid, out RECT found) {
    RECT f = new RECT(); bool ok = false;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p != pid || !IsWindowVisible(h)) return true;
      RECT r; GetWindowRect(h, out r);
      if (r.Right - r.Left > 0 && r.Bottom - r.Top > 0) { f = r; ok = true; }
      return true;
    }, IntPtr.Zero);
    found = f; return ok;
  }
  public static bool HasVisibleWindow(uint pid) {
    bool ok = false;
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) { ok = true; return false; }
      return true;
    }, IntPtr.Zero);
    return ok;
  }
}
"@
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Threading;
public class TWInput {
  [StructLayout(LayoutKind.Sequential)] struct KEYBDINPUT { public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
  [StructLayout(LayoutKind.Sequential)] struct MOUSEINPUT { public int dx; public int dy; public uint mouseData; public uint dwFlags; public uint time; public IntPtr dwExtraInfo; }
  [StructLayout(LayoutKind.Explicit)] struct INPUTUNION { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
  [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public INPUTUNION u; }
  [DllImport("user32.dll", SetLastError=true)] static extern uint SendInput(uint n, INPUT[] inputs, int size);
  [DllImport("user32.dll")] static extern uint MapVirtualKey(uint code, uint mapType);
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  public static void Vk(byte vk, bool up) { keybd_event(vk, (byte)MapVirtualKey(vk, 0), up ? 2u : 0u, UIntPtr.Zero); }
  public static void Chord(byte[] mods, byte key) {
    foreach (var m in mods) { Vk(m, false); Thread.Sleep(30); }
    Vk(key, false); Thread.Sleep(40); Vk(key, true);
    for (int i = mods.Length - 1; i >= 0; i--) { Thread.Sleep(30); Vk(mods[i], true); }
  }
}
"@
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$AE = [System.Windows.Automation.AutomationElement]
$TS = [System.Windows.Automation.TreeScope]
$CT = [System.Windows.Automation.ControlType]
$TrueCond = [System.Windows.Automation.Condition]::TrueCondition

# ---------------------------------------------------------------- UI Automation helpers
function Get-AppWindow([int]$ProcessId, [int]$TimeoutMs = 20000) {
    # A winit process owns several top-level windows (main "天若 OCR" plus a
    # hidden "Winit Thread Event Target"); always pick the titled one.
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        $cond = New-Object System.Windows.Automation.PropertyCondition($AE::ProcessIdProperty, $ProcessId)
        $wins = $AE::RootElement.FindAll($TS::Children, $cond)
        foreach ($w in $wins) {
            try {
                if (([string]$w.Current.Name).Contains("天若 OCR")) { return $w }
            } catch { }
        }
        Start-Sleep -Milliseconds 100
    }
    return $null
}

function Get-Snapshot($Window) {
    $all = $Window.FindAll($TS::Descendants, $TrueCond)
    $texts = New-Object System.Collections.ArrayList
    $buttons = @{}
    $edit = ""
    $raw = New-Object System.Collections.ArrayList
    foreach ($e in $all) {
        try {
            $ct = $e.Current.ControlType
            $name = [string]$e.Current.Name
            [void]$raw.Add(($ct.ProgrammaticName + " [" + $name + "] enabled=" + $e.Current.IsEnabled))
            if ($ct -eq $CT::Edit) {
                $vp = $null
                if ($e.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$vp)) {
                    $edit = [string]$vp.Current.Value
                }
            } elseif ($ct -eq $CT::Button) {
                $buttons[$name] = [bool]$e.Current.IsEnabled
            } elseif ($ct -eq $CT::Text -or $ct -eq $CT::Document) {
                if ($name.Length -gt 0) { [void]$texts.Add($name) }
            }
        } catch { }
    }
    return @{ Texts = $texts; Buttons = $buttons; Edit = $edit; Raw = ($raw -join "`n") }
}

function Wait-Snapshot($Window, [scriptblock]$Predicate, [int]$TimeoutMs) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $last = $null
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        $last = Get-Snapshot $Window
        if (& $Predicate $last) { return @{ Snapshot = $last; Matched = $true; ElapsedMs = $sw.ElapsedMilliseconds } }
        Start-Sleep -Milliseconds 120
    }
    return @{ Snapshot = $last; Matched = $false; ElapsedMs = $sw.ElapsedMilliseconds }
}

function Save-UiaDump($Snapshot, [string]$Path) {
    $body = "TEXTS:`n" + (($Snapshot.Texts | ForEach-Object { "  " + $_ }) -join "`n") +
        "`nEDIT:`n" + $Snapshot.Edit + "`nRAW:`n" + $Snapshot.Raw
    Set-Content -LiteralPath $Path -Value $body -Encoding UTF8
}

function Find-Button($Snapshot, [string]$NamePart) {
    foreach ($key in $Snapshot.Buttons.Keys) {
        if ($key.Contains($NamePart)) { return $Snapshot.Buttons[$key] }
    }
    return $null
}

function Invoke-Button($Window, [string]$NamePart) {
    $all = $Window.FindAll($TS::Descendants, $TrueCond)
    foreach ($e in $all) {
        try {
            if ($e.Current.ControlType -eq $CT::Button -and ([string]$e.Current.Name).Contains($NamePart)) {
                $ip = $null
                if ($e.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$ip)) {
                    $ip.Invoke()
                    return [string]$e.Current.Name
                }
            }
        } catch { }
    }
    return $null
}

# ---------------------------------------------------------------- app / helper process helpers
function Start-App([string]$Path, [hashtable]$EnvVars, [string]$LogPrefix) {
    $EnvVars.APPDATA = $settingsDir
    $EnvVars.TIANRUO_OCR_HOTKEY = 'Ctrl+Shift+F4'
    $EnvVars.TIANRUO_TEXTLINE_ORIENTATION_MODEL = $null
    $params = @{
        FilePath               = $Path
        WorkingDirectory       = (Split-Path -Path $Path -Parent)
        PassThru               = $true
        RedirectStandardOutput = ($LogPrefix + ".out.log")
        RedirectStandardError  = ($LogPrefix + ".err.log")
    }
    $previous = @{}
    try {
        foreach ($key in $EnvVars.Keys) {
            $previous[$key] = [Environment]::GetEnvironmentVariable($key)
            Set-Item -LiteralPath "Env:$key" -Value $EnvVars[$key]
        }
        return (Start-Process @params)
    } finally {
        foreach ($key in $previous.Keys) {
            Set-Item -LiteralPath "Env:$key" -Value $previous[$key]
        }
    }
}

function Stop-Quiet($Process) {
    if ($null -ne $Process) {
        try { if (-not $Process.HasExited) { Stop-Process -Id $Process.Id -Force -ErrorAction SilentlyContinue } } catch { }
    }
}

function Compile-Helper([string]$Source, [string]$Destination, [string]$Target = "exe") {
    $csc = Join-Path $env:WINDIR "Microsoft.NET\Framework64\v4.0.30319\csc.exe"
    if (-not (Test-Path -LiteralPath $csc)) { throw "csc.exe not found at $csc" }
    $needBuild = $true
    if (Test-Path -LiteralPath $Destination) {
        $needBuild = (Get-Item -LiteralPath $Source).LastWriteTimeUtc -gt (Get-Item -LiteralPath $Destination).LastWriteTimeUtc
    }
    if ($needBuild) {
        & $csc /nologo /optimize+ ("/target:" + $Target) /r:System.Windows.Forms.dll /r:System.Drawing.dll ("/out:" + $Destination) $Source | Out-Null
        if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $Destination)) { throw "failed to compile $Source" }
    }
}

function Clear-Editor($Window) {
    $all = $Window.FindAll($TS::Descendants, $TrueCond)
    $edit = $null
    foreach ($e in $all) {
        try { if ($e.Current.ControlType -eq $CT::Edit) { $edit = $e; break } } catch { }
    }
    if ($null -eq $edit) { return $false }
    $r = $edit.Current.BoundingRectangle
    $cx = [int]($r.X + $r.Width / 2); $cy = [int]($r.Y + $r.Height / 2)
    [void][TW]::SetCursorPos($cx, $cy); Start-Sleep -Milliseconds 120
    try {
        [TW]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 60
    } finally {
        [TW]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    }
    Start-Sleep -Milliseconds 200
    [TWInput]::Chord([byte[]]@(0x11), 0x41)   # Ctrl+A
    Start-Sleep -Milliseconds 150
    [TWInput]::Vk(0x2E, $false); Start-Sleep -Milliseconds 60; [TWInput]::Vk(0x2E, $true)
    Start-Sleep -Milliseconds 300
    return $true
}

function Get-SelectionReady([int]$ProcessId, [int]$TimeoutMs) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        $hwnd = [TW]::FindSelection([uint32]$ProcessId)
        if ($hwnd -ne [IntPtr]::Zero) {
            $screen = [System.Windows.Forms.SystemInformation]::VirtualScreen
            $r = New-Object TW+RECT
            $r.Left = $screen.Left; $r.Top = $screen.Top; $r.Right = $screen.Right; $r.Bottom = $screen.Bottom
            return @{ Handle = $hwnd; Rect = $r; ElapsedMs = $sw.ElapsedMilliseconds }
        }
        Start-Sleep -Milliseconds 60
    }
    return $null
}

function Set-AppForeground([int]$ProcessId) {
    $hwnd = [TW]::FindWindow("天若 OCR", [uint32]$ProcessId)
    if ($hwnd -ne [IntPtr]::Zero) { [void][TW]::SetForegroundWindow($hwnd) }
    Start-Sleep -Milliseconds 250
}

# ---------------------------------------------------------------- setup
$null = New-Item -ItemType Directory -Force -Path (Join-Path $OutDir "bin")
$dropExe = Join-Path $OutDir "bin\DropFile.exe"
$targetExe = Join-Path $OutDir "bin\TargetWindow.exe"
$scriptDir = Split-Path -Path $MyInvocation.MyCommand.Path -Parent

$settingsDir = (New-Item -ItemType Directory -Path (Join-Path $OutDir ([Guid]::NewGuid().ToString('N')))).FullName
$app = $null
$target = $null
$exitCode = 1

try {
    $screens = [System.Windows.Forms.Screen]::AllScreens
    $primary = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    Say ("screens: count={0} primary={1}x{2} virtual={3}" -f $screens.Count, $primary.Width, $primary.Height, [System.Windows.Forms.SystemInformation]::VirtualScreen)

    Compile-Helper (Join-Path $scriptDir "DropFile.cs") $dropExe "exe"
    Compile-Helper (Join-Path $scriptDir "TargetWindow.cs") $targetExe "winexe"

    # ------------------------------------------------------------------ 1. missing models
    $stepName = "startup-missing-models"
    try {
        do {
            $missing = Join-Path $OutDir ("missing-models-" + [Guid]::NewGuid().ToString("N"))
        } while (Test-Path -LiteralPath $missing)
        $app = Start-App $Exe @{ TIANRUO_PADDLE_MODELS = $missing; TIANRUO_OCR_MODEL = "small" } (Join-Path $OutDir "missing")
        $win = Get-AppWindow $app.Id 20000
        if ($null -eq $win) { throw ("main window not found within 20s; hasExited=" + $app.HasExited + "; stderr=" + (Get-Content -Raw -ErrorAction SilentlyContinue (Join-Path $OutDir "missing.err.log"))) }
        $res = Wait-Snapshot $win {
            param($s)
            $text = $s.Texts -join ' | '
            $text -match '模型未加载' -and $text -match '初始化失败'
        } 15000
        $snap = $res.Snapshot
        Save-UiaDump $snap (Join-Path $OutDir "missing-uia.txt")
        if (-not $res.Matched) { throw ("engine never reported a load failure within 15s; texts: " + ($snap.Texts -join " | ")) }
        $captureEnabled = Find-Button $snap "截图识别"
        if ($null -eq $captureEnabled) { throw "capture button not found in UI tree" }
        if ($captureEnabled) { throw "capture button must be disabled when the model failed to load" }
        if ($app.HasExited) { throw "app exited unexpectedly" }
        Record "PASS" $stepName ("status shows 模型未加载, error shows 初始化失败, capture disabled; error=" + (($snap.Texts | Where-Object { $_ -match "初始化失败" }) -join " "))
    } catch {
        Record "FAIL" $stepName $_.Exception.Message
    } finally {
        Stop-Quiet $app; $app = $null; Start-Sleep -Milliseconds 400
    }

    # ------------------------------------------------------------------ 2. models load
    $readySnapshot = $null
    $stepName = "startup-models-ready"
    try {
        $app = Start-App $Exe @{ TIANRUO_PADDLE_MODELS = $ModelsDir; TIANRUO_OCR_MODEL = "small" } (Join-Path $OutDir "ready")
        $win = Get-AppWindow $app.Id 20000
        if ($null -eq $win) { throw ("main window not found within 20s; hasExited=" + $app.HasExited + "; stderr=" + (Get-Content -Raw -ErrorAction SilentlyContinue (Join-Path $OutDir "ready.err.log"))) }
        $res = Wait-Snapshot $win { param($s) (($s.Texts -join " | ") -match "PP-OCRv6 Small") -and (($s.Texts -join " | ") -match "拖入 PNG 或 JPEG") } 15000
        $snap = $res.Snapshot
        Save-UiaDump $snap (Join-Path $OutDir "ready-uia.txt")
        $joined = ($snap.Texts -join " | ")
        if (-not $res.Matched) { throw ("engine never reported ready within 15s; texts: " + $joined) }
        $captureEnabled = Find-Button $snap "截图识别"
        if ($captureEnabled -ne $true) { throw "capture button must be enabled once the model is loaded" }
        $copyEnabled = Find-Button $snap "复制全部"
        if ($copyEnabled -ne $false) { throw "copy button must stay disabled while the editor is empty" }
        if ($joined -match "初始化失败") { throw ("unexpected startup error: " + $joined) }
        $readySnapshot = $snap
        Record "PASS" $stepName ("window visible, 'PP-OCRv6 Small' ready after " + $res.ElapsedMs + " ms, capture enabled, copy disabled")
    } catch {
        Record "FAIL" $stepName $_.Exception.Message
    }

    if ($null -ne $app -and -not $app.HasExited -and $null -ne $readySnapshot) {
        $win = Get-AppWindow $app.Id 5000
        $appHwnd = [TW]::FindWindow("天若 OCR", [uint32]$app.Id)

        # -------------------------------------------------------------- 3. drag-and-drop + copy
        $stepName = "drag-drop-ocr-and-copy"
        try {
            Set-AppForeground $app.Id
            $rect = New-Object TW+RECT
            [void][TW]::GetWindowRect($appHwnd, [ref]$rect)
            $tx = [int](($rect.Left + $rect.Right) / 2); $ty = [int](($rect.Top + $rect.Bottom) / 2)
            $sx = [int]($rect.Left + 40); $sy = [int]($rect.Top + 12)
            $dropOut = & $dropExe $Fixture $tx $ty $sx $sy 2>&1 | Out-String
            Say ("  dropfile: " + $dropOut.Trim())
            $res = Wait-Snapshot $win { param($s) (Normalize $s.Edit) -eq $ExpectedText } 20000
            Save-UiaDump $res.Snapshot (Join-Path $OutDir "drop-uia.txt")
            $actual = Normalize $res.Snapshot.Edit
            if (-not $res.Matched) { throw ("editor text mismatch after drop; expected >>>" + $ExpectedText + "<<< actual >>>" + $actual + "<<<") }
            Say ("  OCR text in editor after " + $res.ElapsedMs + " ms")

            Set-Clipboard -Value "tianruo-smoke-cleared"
            Start-Sleep -Milliseconds 150
            $invoked = Invoke-Button $win "复制全部"
            if ($null -eq $invoked) { throw "'复制全部' button not available for invoke" }
            Start-Sleep -Milliseconds 500
            $clip = Normalize (Get-Clipboard -Raw)
            if ($clip -ne $ExpectedText) { throw ("clipboard mismatch; expected >>>" + $ExpectedText + "<<< actual >>>" + $clip + "<<<") }
            Record "PASS" $stepName ("dropped PNG -> editor text matched fixture after " + $res.ElapsedMs + " ms; clipboard matched after invoking '" + $invoked + "'")
        } catch {
            Record "FAIL" $stepName $_.Exception.Message
        }

        # -------------------------------------------------------------- 4. hotkey -> overlay -> Esc
        $stepName = "hotkey-overlay-escape"
        $overlayOk = $false
        try {
            if ($app.HasExited) { throw "app exited before hotkey test" }
            Set-AppForeground $app.Id
            [TWInput]::Chord([byte[]]@(0x11, 0x10), 0x73)
            $found = Get-SelectionReady $app.Id 8000
            if ($null -eq $found) { throw "Ctrl+Shift+F4 之后 8 秒内未进入框选就绪状态" }
            $r = $found.Rect
            Say ("  overlay rect=({0},{1})-({2},{3}) w={4} h={5} after {6} ms" -f $r.Left, $r.Top, $r.Right, $r.Bottom, ($r.Right - $r.Left), ($r.Bottom - $r.Top), $found.ElapsedMs)

            [TWInput]::Vk(0x1B, $false); Start-Sleep -Milliseconds 60; [TWInput]::Vk(0x1B, $true)
            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            $restored = $false
            while ($sw.ElapsedMilliseconds -lt 6000) {
                $stillOverlay = [TW]::FindSelection([uint32]$app.Id) -ne [IntPtr]::Zero
                $small = New-Object TW+RECT
                $hasSmall = $false
                if ([TW]::RectOfVisible([uint32]$app.Id, [ref]$small)) {
                    $hasSmall = (($small.Right - $small.Left) -lt ($primary.Width * 0.8)) -and (($small.Bottom - $small.Top) -lt ($primary.Height * 0.8))
                }
                if (-not $stillOverlay -and $hasSmall) { $restored = $true; break }
                Start-Sleep -Milliseconds 60
            }
            if ($app.HasExited) { throw "app exited after Esc" }
            if (-not $restored) { throw "window did not return to its normal size within 6s after Esc" }
            $after = Get-Snapshot $win
            if ((($after.Texts -join " | ") -match "截图失败")) { throw ("capture error shown after Esc: " + ($after.Texts -join " | ")) }
            $overlayOk = $true
            Record "PASS" $stepName ("框选输入已就绪（" + $found.ElapsedMs + " ms）；Esc 后主窗口恢复，用时 " + $sw.ElapsedMilliseconds + " ms；编辑内容 >>>" + (Normalize $after.Edit).Replace("`n", " / ") + "<<<")
        } catch {
            Record "FAIL" $stepName $_.Exception.Message
        }

        # -------------------------------------------------------------- 5. selection drag -> OCR
        $stepName = "selection-drag-ocr"
        try {
            if (-not $overlayOk) { throw "skipped: overlay test did not pass" }
            if ($screens.Count -ne 1) {
                Record "SKIP" $stepName ("multi-monitor desktop (count=" + $screens.Count + "); smoke covers single monitor only")
            } else {
                $fixtureW = 760; $fixtureH = 260
                if ($primary.Width -lt ($fixtureW + 120) -or $primary.Height -lt ($fixtureH + 160)) { throw ("screen too small for selection test: " + $primary.Width + "x" + $primary.Height) }
                # Clear the editor so a match can only come from the new selection.
                $cleared = Clear-Editor $win
                $afterClear = Normalize (Get-Snapshot $win).Edit
                if (-not $cleared -or $afterClear -ne "") { throw ("could not clear editor before selection test; cleared=" + $cleared + " text=>>>" + $afterClear + "<<<") }
                $tx = [int](($primary.Width - $fixtureW) / 2); $ty = [int](($primary.Height - $fixtureH) / 2)
                $target = Start-Process -FilePath $targetExe -ArgumentList @($Fixture, $tx, $ty, $fixtureW, $fixtureH) -PassThru
                Start-Sleep -Milliseconds 900
                if ($target.HasExited) { throw "target window exited immediately" }

                Set-AppForeground $app.Id
                [TWInput]::Chord([byte[]]@(0x11, 0x10), 0x73)
                $found = Get-SelectionReady $app.Id 8000
                if ($null -eq $found) { throw "拖动前框选输入未就绪" }
                $r = $found.Rect
                $ow = $r.Right - $r.Left; $oh = $r.Bottom - $r.Top
                Say ("  overlay {0}x{1} at ({2},{3}) primary={4}x{5}" -f $ow, $oh, $r.Left, $r.Top, $primary.Width, $primary.Height)
                if ([Math]::Abs($ow - $primary.Width) -gt 2 -or [Math]::Abs($oh - $primary.Height) -gt 2 -or $r.Left -ne 0 -or $r.Top -ne 0) {
                    [TWInput]::Vk(0x1B, $false); Start-Sleep -Milliseconds 60; [TWInput]::Vk(0x1B, $true); Start-Sleep -Milliseconds 500
                    throw ("真实虚拟桌面与单屏夹具坐标不一致；预期 " + $primary.Width + "x" + $primary.Height + " at 0,0")
                }

                $pad = 40
                $x0 = [Math]::Max(0, $tx - $pad); $y0 = [Math]::Max(0, $ty - $pad)
                $x1 = [Math]::Min($primary.Width - 1, $tx + $fixtureW + $pad); $y1 = [Math]::Min($primary.Height - 1, $ty + $fixtureH + $pad)
                # 拖动坐标来自真实桌面夹具，控制窗口始终隐藏且没有可用矩形。
                Say ("  drag screen ({0},{1})->({2},{3}) on the selection popup" -f $x0, $y0, $x1, $y1)

                [void][TW]::SetCursorPos($x0, $y0); Start-Sleep -Milliseconds 150
                try {
                    [TW]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
                    Start-Sleep -Milliseconds 120
                    $steps = 15
                    for ($i = 1; $i -le $steps; $i++) {
                        [void][TW]::SetCursorPos([int]($x0 + ($x1 - $x0) * $i / $steps), [int]($y0 + ($y1 - $y0) * $i / $steps))
                        Start-Sleep -Milliseconds 15
                    }
                    Start-Sleep -Milliseconds 180
                } finally {
                    [TW]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
                }

                $res = Wait-Snapshot $win { param($s) ((Normalize $s.Edit) -like "*天若 OCR 测试样例 2026*") -and ((Normalize $s.Edit) -like "*第二行：实机验收 ABC 123*") } 15000
                Save-UiaDump $res.Snapshot (Join-Path $OutDir "selection-uia.txt")
                $selText = Normalize $res.Snapshot.Edit
                if (-not $res.Matched) {
                    $still = [TW]::FindSelection([uint32]$app.Id) -ne [IntPtr]::Zero
                    throw ("selected region did not OCR to the fixture text after " + $res.ElapsedMs + " ms; stillOverlay=" + $still + "; editor >>>" + $selText + "<<<; texts: " + ($res.Snapshot.Texts -join " | "))
                }
                Record "PASS" $stepName ("drag-selected ({0},{1})->({2},{3}) OCRed to >>>{4}<<< after {5} ms" -f $x0, $y0, $x1, $y1, ($selText -replace "`n", " / "), $res.ElapsedMs)
            }
        } catch {
            Record "FAIL" $stepName $_.Exception.Message
        } finally {
            Stop-Quiet $target; $target = $null
        }

        # -------------------------------------------------------------- 6. close hides to tray
        $stepName = "close-stays-in-tray"
        try {
            if ($app.HasExited) { throw "app exited before close-to-tray test" }
            $snap = Get-Snapshot $win
            $joined = ($snap.Texts -join " | ")
            if ($joined -match "系统托盘不可用") {
                Record "SKIP" $stepName ("tray unavailable in this session: " + $joined)
            } else {
                [void][TW]::PostMessage($appHwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)   # WM_CLOSE
                Start-Sleep -Milliseconds 1200
                if ($app.HasExited) { throw "process exited after WM_CLOSE; expected it to stay in the tray" }
                # Only the titled window counts; winit also owns a small helper window.
                $mainHwnd = [TW]::FindWindow("天若 OCR", [uint32]$app.Id)
                if ($mainHwnd -eq [IntPtr]::Zero) { throw "main window handle not found after WM_CLOSE" }
                if ([TW]::IsWindowVisible($mainHwnd)) { throw "main window is still visible after WM_CLOSE; expected the app to hide to the tray" }
                Record "PASS" $stepName "WM_CLOSE hid the window and the process stayed alive (tray-owned lifetime)"
            }
        } catch {
            Record "FAIL" $stepName $_.Exception.Message
        }
    } else {
        Record "SKIP" "drag-drop-ocr-and-copy" "app not running / model not ready"
        Record "SKIP" "hotkey-overlay-escape" "app not running / model not ready"
        Record "SKIP" "selection-drag-ocr" "app not running / model not ready"
        Record "SKIP" "close-stays-in-tray" "app not running / model not ready"
    }
} catch {
    Record "FAIL" "smoke-harness" $_.Exception.Message
} finally {
    Stop-Quiet $target
    Stop-Quiet $app
    Remove-Item -LiteralPath $settingsDir -Recurse -Force -ErrorAction SilentlyContinue
}

Say ("passed={0} failed={1} skipped={2}" -f $script:Passed, $script:Failed, $script:Skipped)
if ($script:Failed -eq 0 -and $script:Passed -gt 0) { $exitCode = 0 }
exit $exitCode
