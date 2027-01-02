# Use the same Windows CPU runtime for hosted tests and the interactive desktop runner.
$ErrorActionPreference = 'Stop'
$lock = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'onnxruntime.lock.json') -Raw | ConvertFrom-Json
$name = "onnxruntime-win-x64-$($lock.version)"
if ($lock.asset -ne "$name.zip") { throw "Unexpected ONNX Runtime asset name in lock file: $($lock.asset)" }
$source = "https://github.com/microsoft/onnxruntime/releases/download/v$($lock.version)/$name.zip"
if ($lock.source_url -ne $source) { throw "Unexpected ONNX Runtime source URL: $($lock.source_url)" }
$archive = Join-Path $env:RUNNER_TEMP "$name.zip"
Invoke-WebRequest $lock.source_url -OutFile $archive -UseBasicParsing
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $lock.archive_sha256) {
    throw "Unexpected ONNX Runtime $($lock.version) archive SHA-256"
}
$extract = Join-Path $env:RUNNER_TEMP ("ort-" + [guid]::NewGuid().ToString('N'))
Expand-Archive -LiteralPath $archive -DestinationPath $extract
$root = Join-Path $extract $name
if ((Get-Content -LiteralPath (Join-Path $root 'VERSION_NUMBER') -Raw).Trim() -ne $lock.version) {
    throw "Unexpected ONNX Runtime version in $($lock.asset)"
}
foreach ($property in $lock.files.PSObject.Properties) {
    if ($property.Value -notmatch '^[0-9a-f]{64}$') { throw "Invalid locked SHA-256 for $($property.Name)" }
    $path = Join-Path $root ($property.Name -replace '/', [IO.Path]::DirectorySeparatorChar)
    if (-not (Test-Path -LiteralPath $path -PathType Leaf) -or
        (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() -ne $property.Value) {
        throw "Unexpected ONNX Runtime file or SHA-256: $($property.Name)"
    }
}
$runtime = Join-Path $root 'lib'
$dll = Join-Path $runtime 'onnxruntime.dll'
if (-not (Test-Path -LiteralPath $dll -PathType Leaf)) { throw "Missing $dll" }
[IO.File]::AppendAllText($env:GITHUB_ENV, "ORT_DYLIB_PATH=$dll`n")
[IO.File]::AppendAllText($env:GITHUB_ENV, "ONNXRUNTIME_ROOT=$root`n")
[IO.File]::AppendAllText($env:GITHUB_PATH, "$runtime`n")
