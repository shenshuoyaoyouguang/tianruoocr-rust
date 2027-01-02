# allow: SIZE_OK — 单一独立验收入口包含原生输入结构及十二个真实桌面场景，按任务合同保持可直接运行。
param(
    [Parameter(Mandatory = $true)][string]$Probe,
    [Parameter(Mandatory = $true)][string]$OutDir,
    [switch]$Baseline
)
$ErrorActionPreference = 'Stop'
$Probe = [IO.Path]::GetFullPath($Probe)
$OutDir = [IO.Path]::GetFullPath($OutDir)
[void][IO.Directory]::CreateDirectory($OutDir)
$script:Checks = New-Object System.Collections.ArrayList
function Check([string]$Name, $Expected, $Actual, [bool]$Passed) {
    [void]$script:Checks.Add([ordered]@{ name=$Name; expected=$Expected; actual=$Actual; passed=$Passed; files=$script:Files })
}
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
public static class SelectionNative {
    public delegate bool EnumProc(IntPtr h, IntPtr p);
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X,Y; }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left,Top,Right,Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Mouse { public int X,Y; public uint Data,Flags,Time; public UIntPtr Extra; }
    [StructLayout(LayoutKind.Sequential)] public struct Key { public ushort Virtual,Scan; public uint Flags,Time; public UIntPtr Extra; }
    [StructLayout(LayoutKind.Explicit)] public struct Union { [FieldOffset(0)] public Mouse Mouse; [FieldOffset(0)] public Key Key; }
    [StructLayout(LayoutKind.Sequential)] public struct Input { public uint Type; public Union Value; }
    public sealed class Window { public long Handle; public uint Pid; public string Class; public bool Visible; public long Ready; }
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, IntPtr p);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h,StringBuilder s,int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h,int command);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int width,int height,uint flags);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr GetPropW(IntPtr h,string key);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h,out Rect r);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h,ref Point p);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y);
    [DllImport("user32.dll")] public static extern uint SendInput(uint n,Input[] data,int size);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    public static Window[] Windows() {
        var list = new List<Window>();
        EnumWindows(delegate(IntPtr h,IntPtr p) { uint pid; GetWindowThreadProcessId(h,out pid);
            var name=new StringBuilder(256); GetClassNameW(h,name,name.Capacity);
            list.Add(new Window {Handle=h.ToInt64(), Pid=pid, Class=name.ToString(), Visible=IsWindowVisible(h),
                Ready=GetPropW(h,"TianruoSelectionReady").ToInt64()}); return true; },IntPtr.Zero);
        return list.ToArray();
    }
    public static void MouseInput(uint flags,int data) {
        var i=new Input {Type=0,Value=new Union {Mouse=new Mouse {Flags=flags,Data=unchecked((uint)data)}}};
        if(SendInput(1,new[]{i},Marshal.SizeOf(typeof(Input)))!=1) throw new Exception("SendInput 鼠标注入失败");
    }
    public static void Escape(bool up) {
        var i=new Input {Type=1,Value=new Union {Key=new Key {Virtual=27,Flags=up?2u:0u}}};
        if(SendInput(1,new[]{i},Marshal.SizeOf(typeof(Input)))!=1) throw new Exception("SendInput 键盘注入失败");
    }
    public static int[] Analyze(string file,int width,int height,bool marker) {
        byte[] b=File.ReadAllBytes(file); int edge=0,green=0,alpha=0;
        if(b.Length!=width*height*4) throw new Exception("原始图像长度不符");
        for(int y=0;y<height;y++) for(int x=0;x<width;x++) { int i=(y*width+x)*4;
            if(b[i+3]!=255) alpha++;
            if((x==0||y==0||x==width-1||y==height-1) && (b[i]!=129||b[i+1]!=83||b[i+2]!=37)) edge++;
            if(marker&&x>=40&&x<160&&y>=40&&y<120 && (b[i]!=0||b[i+1]!=255||b[i+2]!=0)) green++;
        } return new[]{edge,green,alpha};
    }
}
'@
[void][SelectionNative]::SetProcessDpiAwarenessContext([IntPtr](-4))
function Wait-Until([scriptblock]$Condition, [int]$Timeout=8000) {
    $clock=[Diagnostics.Stopwatch]::StartNew()
    do { if (& $Condition) { return $true }; Start-Sleep -Milliseconds 10 } while ($clock.ElapsedMilliseconds -lt $Timeout)
    return $false
}
function Save-Json($Value,[string]$File) { $Value | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $File -Encoding UTF8 }
function Events { @(if(Test-Path $script:EventFile) { Get-Content -LiteralPath $script:EventFile | ForEach-Object { $_ | ConvertFrom-Json } }) }
function Move-Pointer([int]$X,[int]$Y) { if(-not [SelectionNative]::SetCursorPos($script:Origin.X+$X,$script:Origin.Y+$Y)) { throw '鼠标定位失败' } }
function Mouse([string]$Button,[bool]$Up=$false) {
    $flags=@{left=@(2,4);right=@(8,16);middle=@(32,64);x1=@(128,256);x2=@(128,256)}
    $data=0; if($Button -eq 'x1'){$data=1}; if($Button -eq 'x2'){$data=2}
    [SelectionNative]::MouseInput($flags[$Button][[int]$Up],$data)
    if($Up){[void]$script:Held.Remove($Button)}else{[void]$script:Held.Add($Button)}
}
function Screenshot([string]$Name) {
    $bmp=New-Object Drawing.Bitmap 560,420
    $g=[Drawing.Graphics]::FromImage($bmp)
    try { $g.CopyFromScreen($script:Origin.X,$script:Origin.Y,0,0,$bmp.Size); $bmp.Save((Join-Path $script:SceneDir $Name),[Drawing.Imaging.ImageFormat]::Bmp)
        return ,@($bmp.GetPixel(40,40),$bmp.GetPixel(460,340),$bmp.GetPixel(150,150),$bmp.GetPixel(80,100))
    } finally { $g.Dispose(); $bmp.Dispose() }
}
function Rgb($Color) { '{0},{1},{2}' -f $Color.R,$Color.G,$Color.B }
function Cancel([string]$Kind) {
    switch($Kind) {
        'escape' { [SelectionNative]::Escape($false); [SelectionNative]::Escape($true) }
        'right' { Mouse right }
        'channel' { [IO.File]::WriteAllText((Join-Path $script:SceneDir 'cancel.request'),'cancel') }
        'disconnect' { [IO.File]::WriteAllText((Join-Path $script:SceneDir 'disconnect.request'),'disconnect') }
    }
}
$scenarios=@('forward','reverse','escape','right','channel','disconnect','escape-held','right-held','channel-held','buttons-wheel','tiny','minimum')
$script:Files=@('suite.json')
$interactive=[Environment]::UserInteractive -and [SelectionNative]::GetSystemMetrics(0) -gt 0
Check 'interactive-desktop' $true $interactive $interactive
Check 'input-structure-size' $(if([IntPtr]::Size -eq 8){40}else{28}) ([Runtime.InteropServices.Marshal]::SizeOf([type][SelectionNative+Input])) ([Runtime.InteropServices.Marshal]::SizeOf([type][SelectionNative+Input]) -eq $(if([IntPtr]::Size -eq 8){40}else{28}))
if(-not $interactive) { Save-Json $script:Checks (Join-Path $OutDir 'suite.json'); exit 1 }
$csc=Join-Path $env:WINDIR 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
$fixtureExe=Join-Path $OutDir 'SelectionFixture.exe'
& $csc /nologo /target:winexe /reference:System.Windows.Forms.dll /reference:System.Drawing.dll "/out:$fixtureExe" (Join-Path $PSScriptRoot 'SelectionFixture.cs') *> (Join-Path $OutDir 'fixture-build.txt')
if($LASTEXITCODE -ne 0) { Check 'fixture-build' 0 $LASTEXITCODE $false; Save-Json $script:Checks (Join-Path $OutDir 'suite.json'); exit 1 }
foreach($scenario in $scenarios) {
    $script:SceneDir=Join-Path $OutDir $scenario
    if(Test-Path $script:SceneDir){throw ('证据目录已存在，请使用新的输出位置：'+$script:SceneDir)}
    [void][IO.Directory]::CreateDirectory($script:SceneDir)
    $script:Files=@("$scenario/result.json","$scenario/events.jsonl","$scenario/frames.jsonl","$scenario/samples.json","$scenario/drag.bmp")
    $script:EventFile=Join-Path $script:SceneDir 'events.jsonl'
    $script:Held=New-Object 'Collections.Generic.HashSet[string]'
    $fixture=$null; $process=$null
    try {
        $fixture=Start-Process -FilePath $fixtureExe -ArgumentList @('--out-dir',('"'+$script:SceneDir+'"')) -WindowStyle Hidden -PassThru
        if(-not (Wait-Until {Test-Path (Join-Path $script:SceneDir 'fixture.json')})) { throw '夹具未就绪' }
        $info=Get-Content (Join-Path $script:SceneDir 'fixture.json') -Raw | ConvertFrom-Json
        [void][SelectionNative]::ShowWindow([IntPtr]$info.hwnd,5)
        if(-not [SelectionNative]::SetWindowPos([IntPtr]$info.hwnd,[IntPtr](-1),0,0,0,0,0x53)){throw '无法将夹具放到可见前台'}
        [void][SelectionNative]::SetForegroundWindow([IntPtr]$info.hwnd)
        $script:Origin=New-Object SelectionNative+Point
        $rect=New-Object SelectionNative+Rect
        if(-not [SelectionNative]::GetClientRect([IntPtr]$info.hwnd,[ref]$rect) -or -not [SelectionNative]::ClientToScreen([IntPtr]$info.hwnd,[ref]$script:Origin)) { throw '无法读取夹具物理坐标' }
        $clientVisible=$info.client_visible -eq $true -and $rect.Right -eq 560 -and $rect.Bottom -eq 420
        Check "$scenario/fixture-client-visible" $true $clientVisible $clientVisible
        if(-not $clientVisible){throw '夹具完整客户区不可见'}
        Move-Pointer 510 370
        $knownBackground=Wait-Until {
            $script:Before=Screenshot 'before.bmp'
            (Rgb $script:Before[0]) -eq '37,83,129' -and (Rgb $script:Before[1]) -eq '37,83,129'
        }
        $before=$script:Before
        Check "$scenario/fixture-background" @('37,83,129','37,83,129') @((Rgb $before[0]),(Rgb $before[1])) $knownBackground
        if(-not $knownBackground){throw '夹具没有真实显示，禁止用桌面背景作为验收依据'}
        $process=Start-Process -FilePath $Probe -ArgumentList @('--out-dir',('"'+$script:SceneDir+'"'),'--cancel-file',('"'+(Join-Path $script:SceneDir 'cancel.request')+'"'),'--disconnect-file',('"'+(Join-Path $script:SceneDir 'disconnect.request')+'"')) -WindowStyle Hidden -PassThru -RedirectStandardError (Join-Path $script:SceneDir 'probe-stderr.txt')
        $retainedHandle=$process.Handle
        $ready=Wait-Until { @([SelectionNative]::Windows() | Where-Object {$_.Pid -eq $process.Id -and $_.Class -eq 'TianruoScreenSelection' -and ($_.Ready -eq 1 -or ($Baseline -and $_.Visible))}).Count -gt 0 }
        Check "$scenario/ready" $true $ready $ready
        if(-not $ready) { Save-Json ([SelectionNative]::Windows()) (Join-Path $script:SceneDir 'windows.json'); Get-Process | Select-Object Id,ProcessName,HasExited | ConvertTo-Json | Set-Content (Join-Path $script:SceneDir 'processes.json'); throw '框选未在八秒内就绪' }
        $eventStart=@(Events).Count
        $drag=$scenario -in @('forward','reverse','escape-held','right-held','channel-held','buttons-wheel','tiny','minimum')
        if($drag) {
            $a=@(80,80); $b=@(400,280)
            if($scenario -eq 'reverse'){$a=@(400,280);$b=@(80,80)}
            if($scenario -eq 'tiny'){$b=@(83,120)}
            if($scenario -eq 'minimum'){$b=@(84,84)}
            Move-Pointer $a[0] $a[1]; Start-Sleep -Milliseconds 60; Mouse left; Start-Sleep -Milliseconds 80
            for($step=1;$step -le 8;$step++){ Move-Pointer ([int]($a[0]+($b[0]-$a[0])*$step/8)) ([int]($a[1]+($b[1]-$a[1])*$step/8)); Start-Sleep -Milliseconds 15 }
            if($scenario -in @('forward','reverse')) {
                $outlineVisible=Wait-Until {
                    $script:OutlineCount=@([SelectionNative]::Windows() | Where-Object {$_.Pid -eq $process.Id -and $_.Class -eq 'TianruoSelectionOutline' -and $_.Visible}).Count
                    $outlineFrame=Screenshot 'outline-check.bmp'
                    $script:OutlineRgb=Rgb $outlineFrame[3]
                    $script:OutlineCount -eq 4 -and $script:OutlineRgb -eq '37,99,235'
                }
                Check "$scenario/visible-outline-windows" 4 $script:OutlineCount ($outlineVisible -and $script:OutlineCount -eq 4)
                Check "$scenario/outline-rgb" '37,99,235' $script:OutlineRgb ($outlineVisible -and $script:OutlineRgb -eq '37,99,235')
                $samples=@(); $staticOk=$true
                for($index=0;$index -lt 8;$index++) {
                    Start-Sleep -Milliseconds 100
                    $colors=Screenshot ('sample-{0}.bmp' -f $index)
                    $samples+=@{utc=[DateTime]::UtcNow.ToString('O');static1=(Rgb $colors[0]);static2=(Rgb $colors[1]);dynamic=(Rgb $colors[2]);file=('sample-{0}.bmp' -f $index)}
                    if((Rgb $colors[0]) -ne (Rgb $before[0]) -or (Rgb $colors[1]) -ne (Rgb $before[1])){$staticOk=$false}
                }
                Save-Json $samples (Join-Path $script:SceneDir 'samples.json')
                Check "$scenario/static-rgb-unchanged" @((Rgb $before[0]),(Rgb $before[1])) @($samples | ForEach-Object {@($_.static1,$_.static2)}) $staticOk
                $distinct=@($samples | ForEach-Object {$_.dynamic} | Select-Object -Unique)
                Check "$scenario/dynamic-keeps-updating" '至少两种颜色' $distinct ($distinct.Count -ge 2)
            }
            $null=Screenshot 'drag.bmp'
            if($scenario -eq 'buttons-wheel') {
                $moveStart=@(Events).Count
                $movement=@()
                foreach($point in @(@(337,233),@(371,251))) {
                    Move-Pointer $point[0] $point[1]
                    $arrived=Wait-Until { @(Events | Select-Object -Skip $moveStart | Where-Object {$_.message -eq 0x200 -and $_.x -eq $point[0] -and $_.y -eq $point[1]}).Count -gt 0 } 1000
                    $movement+=@{x=$point[0];y=$point[1];arrived=$arrived;left_held=$script:Held.Contains('left');probe_running=(-not $process.HasExited);observed_utc=[DateTime]::UtcNow.ToString('O')}
                }
                Save-Json @{observations=$movement;events=@(Events | Select-Object -Skip $moveStart)} (Join-Path $script:SceneDir 'held-movement.json')
                $movementOk=@($movement | Where-Object {-not $_.arrived -or -not $_.left_held -or -not $_.probe_running}).Count -eq 0
                Check "$scenario/movement-reaches-fixture" '左键保持且探针运行时收到两个指定坐标' $movement $movementOk
                Move-Pointer $b[0] $b[1]
                foreach($button in @('middle','x1','x2')){Mouse $button;Mouse $button $true}
                foreach($flag in @(0x800,0x1000)){foreach($delta in @(120,-120)){[SelectionNative]::MouseInput($flag,$delta)}}
            }
            if($scenario -like '*-held') {
                Cancel ($scenario -replace '-held$','')
                Start-Sleep -Milliseconds 80
                $cancelPixels=Screenshot 'cancel-held.bmp'
                $outlines=@([SelectionNative]::Windows() | Where-Object {$_.Pid -eq $process.Id -and $_.Class -eq 'TianruoSelectionOutline' -and $_.Visible})
                Check "$scenario/border-gone" @('0 outlines','37,83,129') @($outlines.Count,(Rgb $cancelPixels[3])) ($outlines.Count -eq 0 -and (Rgb $cancelPixels[3]) -eq '37,83,129')
                Check "$scenario/waits-for-release" $false $process.HasExited (-not $process.HasExited)
                Start-Sleep -Milliseconds 220
                Start-Sleep -Milliseconds 50
                Mouse left $true
                if($scenario -eq 'right-held'){Start-Sleep -Milliseconds 50; Check "$scenario/waits-for-right-release" $false $process.HasExited (-not $process.HasExited); Mouse right $true}
            } else {
                if($scenario -in @('forward','reverse','buttons-wheel')) {
                    [IO.File]::WriteAllText((Join-Path $script:SceneDir 'final-frame.request'),'green')
                    $finalReady=Wait-Until {Test-Path (Join-Path $script:SceneDir 'final-frame.ready')}
                    Check "$scenario/final-frame-drawn" $true $finalReady $finalReady
                    $final=Screenshot 'final-before-release.bmp'
                    Check "$scenario/final-green-visible" '0,255,0' (Rgb $final[2]) ((Rgb $final[2]) -eq '0,255,0')
                }
                Mouse left $true
            }
        } else { Cancel $scenario; if($scenario -eq 'right'){Mouse right $true} }
        $ended=Wait-Until {$process.HasExited} 5000
        Check "$scenario/returned" $true $ended $ended
        if(-not $ended){throw '框选未正常结束'}
        $process.Refresh()
        $process.WaitForExit()
        Check "$scenario/exit-code" 0 $process.ExitCode ($process.ExitCode -eq 0)
        $result=Get-Content (Join-Path $script:SceneDir 'result.json') -Raw | ConvertFrom-Json
        $expected=if($scenario -in @('forward','reverse','buttons-wheel','minimum')){'selected'}else{'cancelled'}
        Check "$scenario/status" $expected $result.status ($result.status -eq $expected)
        if($expected -eq 'selected' -and $result.status -eq 'selected') {
            $size=if($scenario -eq 'minimum'){@(4,4)}else{@(320,200)}
            Check "$scenario/dimensions" $size @($result.width,$result.height) ($result.width -eq $size[0] -and $result.height -eq $size[1])
            $counts=[SelectionNative]::Analyze((Join-Path $script:SceneDir 'image.bgra'),$result.width,$result.height,($scenario -ne 'minimum'))
            Check "$scenario/image-has-no-border" 0 $counts[0] ($counts[0] -eq 0)
            if($scenario -ne 'minimum'){Check "$scenario/image-is-latest-green" 0 $counts[1] ($counts[1] -eq 0)}
            Check "$scenario/image-alpha-opaque" 0 $counts[2] ($counts[2] -eq 0)
        } elseif($expected -eq 'cancelled') {
            $images=@(Get-ChildItem $script:SceneDir -Filter 'image.*')
            Check "$scenario/cancel-has-no-image" 0 $images.Count ($images.Count -eq 0)
        }
        Start-Sleep -Milliseconds 80
        $during=@(Events | Select-Object -Skip $eventStart)
        Save-Json $during (Join-Path $script:SceneDir 'selection-events.json')
        $buttons=@($during | Where-Object {$_.message -ne 0x200})
        Check "$scenario/input-not-leaked" 0 $buttons.Count ($buttons.Count -eq 0)
    } catch {
        Check "$scenario/execution" '场景完整执行' $_.Exception.Message $false
        $_ | Out-String | Set-Content (Join-Path $script:SceneDir 'failure.txt')
    } finally {
        $cleanupErrors=New-Object System.Collections.ArrayList
        $forced=$false
        try {
            foreach($button in @($script:Held)) {
                try { Mouse $button $true } catch { [void]$cleanupErrors.Add("释放 $button 失败："+$_.Exception.Message) }
            }
            try { [SelectionNative]::Escape($true) } catch { [void]$cleanupErrors.Add('释放 Escape 失败：'+$_.Exception.Message) }
        } finally {
            try {
                if($null -ne $process -and -not $process.HasExited){Stop-Process -Id $process.Id -Force; $process.WaitForExit(); $forced=$true}
            } catch { [void]$cleanupErrors.Add('停止探针失败：'+$_.Exception.Message) }
        }
        if($null -ne $fixture -and -not $fixture.HasExited) {
            try {
                $recoverStart=@(Events).Count
                Move-Pointer 480 350; Start-Sleep -Milliseconds 50; Mouse left; Mouse left $true; Start-Sleep -Milliseconds 120
                $recovery=@(Events | Select-Object -Skip $recoverStart)
                Save-Json $recovery (Join-Path $script:SceneDir 'recovery-events.json')
                $down=@($recovery | Where-Object {$_.message -eq 0x201}).Count
                $up=@($recovery | Where-Object {$_.message -eq 0x202}).Count
                Check "$scenario/input-restored" @(1,1) @($down,$up) ($down -eq 1 -and $up -eq 1)
            } catch { Check "$scenario/input-restored" @(1,1) $_.Exception.Message $false }
            try { Stop-Process -Id $fixture.Id -Force; $fixture.WaitForExit() } catch { [void]$cleanupErrors.Add('停止夹具失败：'+$_.Exception.Message) }
        }
        Check "$scenario/cleanup" 0 $cleanupErrors.Count ($cleanupErrors.Count -eq 0)
        try { Save-Json @{probe_forced_stop=$forced;errors=@($cleanupErrors)} (Join-Path $script:SceneDir 'cleanup.json') }
        finally { Save-Json $script:Checks (Join-Path $OutDir 'suite.json') }
    }
}
$failed=@($script:Checks | Where-Object {-not $_.passed})
Save-Json @{utc=[DateTime]::UtcNow.ToString('O');passed=($failed.Count -eq 0);checks=$script:Checks.Count;failed=$failed.Count;baseline=[bool]$Baseline;probe=$Probe} (Join-Path $OutDir 'summary.json')
Write-Output ('检查 {0} 条，失败 {1} 条。证据：{2}' -f $script:Checks.Count,$failed.Count,$OutDir)
if($failed.Count -gt 0){exit 1}
exit 0
