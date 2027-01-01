# Use the same Windows CPU runtime for hosted tests and the interactive desktop runner.
# T10：版本与归档哈希须和 tools/package-runtime.ps1 的来源及文件哈希一起核对。
$ErrorActionPreference = 'Stop'
$name = 'onnxruntime-win-x64-1.31.0'
$archive = Join-Path $env:RUNNER_TEMP "$name.zip"
Invoke-WebRequest "https://github.com/microsoft/onnxruntime/releases/download/v1.31.0/$name.zip" -OutFile $archive -UseBasicParsing
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne '3958d8a44984160692c1b4ffd0de3cb48f8c39f9d34bb31e433db06e30b82195') {
    throw 'Unexpected ONNX Runtime 1.31 archive SHA-256'
}
Expand-Archive -LiteralPath $archive -DestinationPath $env:RUNNER_TEMP -Force
$runtime = Join-Path $env:RUNNER_TEMP "$name/lib"
$dll = Join-Path $runtime 'onnxruntime.dll'
if (-not (Test-Path -LiteralPath $dll -PathType Leaf)) { throw "Missing $dll" }
[IO.File]::AppendAllText($env:GITHUB_ENV, "ORT_DYLIB_PATH=$dll`n")
[IO.File]::AppendAllText($env:GITHUB_PATH, "$runtime`n")
