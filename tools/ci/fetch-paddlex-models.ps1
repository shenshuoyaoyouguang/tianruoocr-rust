#!/usr/bin/env pwsh
# Fetch the official PaddleX PP-OCRv6 small ONNX detector/recognizer so the
# opt-in model tests (`cargo test ... -- --ignored`) can run in CI or locally.
#
# The archives are downloaded from the public PaddleX model storage, verified
# against pinned SHA-256 digests, then extracted into the layout the app expects:
#   <Destination>/PP-OCRv6_small_det_onnx/{inference.onnx,inference.yml}
#   <Destination>/PP-OCRv6_small_rec_onnx/{inference.onnx,inference.yml}
#
# Model weights are never stored in this repository.
#
# Usage: pwsh tools/ci/fetch-paddlex-models.ps1 [-Destination <dir>]
param(
    [string]$Destination = (Join-Path $HOME ".paddlex/official_models")
)

$ErrorActionPreference = "Stop"
$baseUrl = "https://paddle-model-ecology.bj.bcebos.com/paddlex/official_inference_model/paddle3.0.0"
$models = @(
    @{
        Name    = "PP-OCRv6_small_det_onnx"
        Archive = "PP-OCRv6_small_det_onnx_infer.tar"
        Sha256  = "D218F6FBF0F1C23D2161BD6AC7F5EAA6104FA89955C09290497E31008E2618E4"
        Files   = @{
            "inference.onnx" = "D73E0058B7A8086BBD57F3D10B8BCD4FF95363F67E06E2762B5E814FE9C9410E"
            "inference.yml"  = "193F435274BF9F0B5F71A929BBFBCF148282DF7E633B34E7C373E8F44741B516"
        }
    },
    @{
        Name    = "PP-OCRv6_small_rec_onnx"
        Archive = "PP-OCRv6_small_rec_onnx_infer.tar"
        Sha256  = "D267AB077A44A0EEDB1EA8F8C542D263F211DE8E9D7A029BF9FCFFF7E5A88FB1"
        Files   = @{
            "inference.onnx" = "5435FD747C9E0EFE15A96D0B378D5BD157E9492ED8FD80EDF08F30D02FA24634"
            "inference.yml"  = "AB078671BB49F06228EADCCD34F1BB501E157F7A047095FFB943BA81512C77D1"
        }
    }
)

# Pin the extracted bytes too, so restored caches and local installs can be verified offline.
function Test-ModelFiles($Directory, $Files) {
    foreach ($name in $Files.Keys) {
        $path = Join-Path $Directory $name
        if (-not (Test-Path -LiteralPath $path -PathType Leaf) -or
            (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash -ne $Files[$name]) {
            return $false
        }
    }
    return $true
}

New-Item -ItemType Directory -Force -Path $Destination | Out-Null
$work = Join-Path ([IO.Path]::GetTempPath()) ("tianruo-models-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $work | Out-Null

try {
    foreach ($model in $models) {
        $target = Join-Path $Destination $model.Name
        if (Test-ModelFiles $target $model.Files) {
            Write-Host "verified $target"
            continue
        }

        $archive = Join-Path $work $model.Archive
        Write-Host "downloading $($model.Archive)"
        Invoke-WebRequest -Uri "$baseUrl/$($model.Archive)" -OutFile $archive -UseBasicParsing
        $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash
        if ($hash -ne $model.Sha256) {
            throw "SHA-256 mismatch for $($model.Archive): got $hash"
        }

        $extract = Join-Path $work $model.Name
        New-Item -ItemType Directory -Force -Path $extract | Out-Null
        & tar -xf $archive -C $extract
        if ($LASTEXITCODE -ne 0) {
            throw "tar failed for $($model.Archive)"
        }
        $inner = Join-Path $extract ($model.Archive -replace '\.tar$', '')
        if (-not (Test-ModelFiles $inner $model.Files)) {
            throw "Missing or mismatched model files in $($model.Archive)"
        }
        New-Item -ItemType Directory -Force -Path $target | Out-Null
        foreach ($name in $model.Files.Keys) {
            Copy-Item -LiteralPath (Join-Path $inner $name) -Destination $target -Force
        }
        if (-not (Test-ModelFiles $target $model.Files)) {
            throw "Model file verification failed in $target"
        }
        Write-Host "installed $target"
    }
} finally {
    Remove-Item -Recurse -Force -LiteralPath $work -ErrorAction SilentlyContinue
}

Write-Host "official PP-OCRv6 small models ready in: $Destination"
