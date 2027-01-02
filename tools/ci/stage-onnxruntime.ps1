param(
    [Parameter(Mandatory)][string]$Destination
)

$ErrorActionPreference = 'Stop'
$lock = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'onnxruntime.lock.json') -Raw | ConvertFrom-Json
$runtimeDll = $env:ORT_DYLIB_PATH
if (-not $runtimeDll) { throw 'ORT_DYLIB_PATH is not set. Run setup-onnxruntime.ps1 first.' }
$runtimeRoot = Split-Path (Split-Path $runtimeDll -Parent) -Parent
$destinationPath = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
New-Item -ItemType Directory -Force -Path $destinationPath | Out-Null

$files = foreach ($property in $lock.files.PSObject.Properties) {
    if ($property.Value -notmatch '^[0-9a-f]{64}$') { throw "Invalid locked SHA-256 for $($property.Name)" }
    $source = Join-Path $runtimeRoot ($property.Name -replace '/', [IO.Path]::DirectorySeparatorChar)
    if (-not (Test-Path -LiteralPath $source -PathType Leaf) -or
        (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash.ToLowerInvariant() -ne $property.Value) {
        throw "ONNX Runtime file is missing or mismatched: $($property.Name)"
    }
    $destinationFile = Join-Path $destinationPath (Split-Path $property.Name -Leaf)
    Copy-Item -LiteralPath $source -Destination $destinationFile -Force
    [ordered]@{
        name = Split-Path $property.Name -Leaf
        sha256 = (Get-FileHash -LiteralPath $destinationFile -Algorithm SHA256).Hash.ToLowerInvariant()
    }
}

if (-not (Test-Path -LiteralPath (Join-Path $destinationPath 'tianruo-desktop.exe') -PathType Leaf)) {
    throw "Destination does not contain tianruo-desktop.exe: $destinationPath"
}
[ordered]@{
    version = $lock.version
    source = $lock.source_url
    archive_sha256 = $lock.archive_sha256
    files = @($files)
} | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $destinationPath 'onnxruntime.json') -Encoding utf8
