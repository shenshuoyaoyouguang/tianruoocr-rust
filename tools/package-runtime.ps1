# Build from the repository root on Windows:
# cargo build --locked --release --target x86_64-pc-windows-msvc -p tianruo-desktop
# cargo build --locked --release --target x86_64-pc-windows-msvc -p tianruo-onnx --example probe
# Extract the Microsoft CPU ZIP below. Use the x64 Microsoft.VC143.CRT directory
# from Visual Studio's VC/Redist/MSVC tree and a single-input float32 smoke model.
# ./tools/package-runtime.ps1 -OrtDir ./onnxruntime-win-x64-1.31.0 -CrtDir ./Microsoft.VC143.CRT -Model ./mul_1.onnx -Shape 3,2
#
# Windows race check: set a breakpoint on the Directory.Move line and run the
# example with -Destination ./race-test in a fresh directory. At the breakpoint,
# run New-Item -ItemType Directory -Path $Destination, then continue. Expect an
# error, an empty race-test, no race-test.* staging directory, and the original
# PATH and ORT_DYLIB_PATH values.
param(
    [Parameter(Mandatory)][string]$OrtDir,
    [Parameter(Mandatory)][string]$CrtDir,
    [Parameter(Mandatory)][string]$Model,
    [Parameter(Mandatory)][int[]]$Shape,
    [string]$BuildDir = "$PSScriptRoot/../target/x86_64-pc-windows-msvc/release",
    [string]$Destination = "$PSScriptRoot/../target/tianruo-win-x64"
)

$ErrorActionPreference = 'Stop'
# T10：版本、来源与文件哈希须和 tools/ci/setup-onnxruntime.ps1 的归档哈希一起核对。
$version = '1.31.0'
$source = 'https://github.com/microsoft/onnxruntime/releases/download/v1.31.0/onnxruntime-win-x64-1.31.0.zip'
$expected = @{
    'lib/onnxruntime.dll' = '0c42dc4e278f0968fdf9ebf1b1e54a74c657a9942e70803e453c91993451cf4c'
    'lib/onnxruntime_providers_shared.dll' = 'e45d471ea2a842b268c51291b96d53568b0dae10807f43d1fb7dc0eb84e83723'
    'LICENSE' = 'c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674'
    'ThirdPartyNotices.txt' = 'c53a76501ef60db6f865f20599f220761201ac4057683acefdab37d861b86622'
}

function Assert-X64([string]$Path) {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        if ($reader.ReadUInt16() -ne 0x5A4D) { throw "Invalid DOS header: $Path" }
        $reader.BaseStream.Position = 0x3C
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw "Expected an x64 PE file: $Path"
        }
    } finally {
        $reader.Dispose()
    }
}

if (Test-Path -LiteralPath $Destination) { throw "Destination already exists: $Destination" }
$Destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination).TrimEnd('\', '/')
if ((Get-Content -LiteralPath "$OrtDir/VERSION_NUMBER" -Raw).Trim() -ne $version) {
    throw "Expected ONNX Runtime $version from $source"
}
$modelPath = (Get-Item -LiteralPath $Model).FullName
$stage = (New-Item -ItemType Directory -Path "$Destination.$([guid]::NewGuid())").FullName
try {
    foreach ($name in $expected.Keys) {
        $file = Copy-Item -LiteralPath "$OrtDir/$name" -Destination $stage -PassThru
        if ((Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash -ne $expected[$name]) {
            throw "Unexpected SHA-256 for $name. Extract $source"
        }
    }
    foreach ($dll in 'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
        Copy-Item -LiteralPath "$CrtDir/$dll" -Destination $stage
    }
    Copy-Item -LiteralPath "$BuildDir/tianruo-desktop.exe", "$BuildDir/examples/probe.exe" -Destination $stage
    $files = foreach ($file in Get-ChildItem -LiteralPath $stage -File) {
        if ($file.Extension -in '.dll', '.exe') { Assert-X64 $file.FullName }
        [ordered]@{
            name = $file.Name
            sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
            version = $file.VersionInfo.FileVersion
        }
    }

    $oldPath = $env:PATH
    $oldOrt = $env:ORT_DYLIB_PATH
    try {
        $env:PATH = "$env:SystemRoot/System32"
        $env:ORT_DYLIB_PATH = $null
        & "$stage/probe.exe" $modelPath ($Shape -join ',')
        if ($LASTEXITCODE -ne 0) { throw "ONNX probe failed with exit code $LASTEXITCODE" }
    } finally {
        $env:PATH = $oldPath
        $env:ORT_DYLIB_PATH = $oldOrt
    }
    [ordered]@{
        target = 'x86_64-pc-windows-msvc'
        provider = 'CPU'
        onnxruntime = $version
        source = $source
        files = $files
    } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath "$stage/runtime.json" -Encoding UTF8
    # Directory.Move fails if another publisher created the destination during staging.
    [IO.Directory]::Move($stage, $Destination)
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
