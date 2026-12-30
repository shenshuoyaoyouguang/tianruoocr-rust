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
    },
    @{
        Name    = "PP-OCRv6_small_rec_onnx"
        Archive = "PP-OCRv6_small_rec_onnx_infer.tar"
        Sha256  = "D267AB077A44A0EEDB1EA8F8C542D263F211DE8E9D7A029BF9FCFFF7E5A88FB1"
    }
)

New-Item -ItemType Directory -Force -Path $Destination | Out-Null
$work = Join-Path ([IO.Path]::GetTempPath()) ("tianruo-models-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $work | Out-Null

try {
    foreach ($model in $models) {
        $target = Join-Path $Destination $model.Name
        $filesPresent = @("inference.onnx", "inference.yml") | ForEach-Object {
            Test-Path -LiteralPath (Join-Path $target $_)
        }
        if ($filesPresent -notcontains $false) {
            Write-Host "already present: $target"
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
        if (-not (Test-Path -LiteralPath $inner)) {
            throw "unexpected archive layout for $($model.Archive): missing $inner"
        }
        if (Test-Path -LiteralPath $target) {
            Remove-Item -Recurse -Force -LiteralPath $target
        }
        Move-Item -LiteralPath $inner -Destination $target
        foreach ($file in "inference.onnx", "inference.yml") {
            if (-not (Test-Path -LiteralPath (Join-Path $target $file))) {
                throw "missing $file in $target"
            }
        }
        Write-Host "installed $target"
    }
} finally {
    Remove-Item -Recurse -Force -LiteralPath $work -ErrorAction SilentlyContinue
}

Write-Host "official PP-OCRv6 small models ready in: $Destination"
