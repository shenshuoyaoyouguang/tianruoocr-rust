[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidateRange(1, [int]::MaxValue)]
    [int] $DesktopPid,

    [Parameter(Mandatory = $true)]
    [string] $InstallerPath,

    [Parameter(Mandatory = $true)]
    [string] $InstallDir,

    [Parameter(Mandatory = $true)]
    [string] $AppExePath,

    [string[]] $CacheFiles = @()
)

$ErrorActionPreference = 'Stop'
$installer = $null
$cleanupFiles = @()
$installSucceeded = $false

try {
    $installer = (Resolve-Path -LiteralPath $InstallerPath -ErrorAction Stop).Path
    if ([IO.Path]::GetFileName($installer) -notmatch '^TianruoOCR-v\d+\.\d+\.\d+-win-x64-setup\.exe$' -or
        (Get-Item -LiteralPath $installer).PSIsContainer) {
        throw 'InstallerPath must name a versioned TianruoOCR Windows x64 setup executable.'
    }

    $installRoot = [IO.Path]::GetFullPath($InstallDir).TrimEnd('\') + '\'
    if (-not (Test-Path -LiteralPath $installRoot -PathType Container)) {
        throw 'InstallDir must be an existing directory.'
    }
    $appExe = (Resolve-Path -LiteralPath $AppExePath -ErrorAction Stop).Path
    if (-not $appExe.StartsWith($installRoot, [StringComparison]::OrdinalIgnoreCase) -or
        [IO.Path]::GetFileName($appExe) -ine 'tianruo-desktop.exe' -or
        (Get-Item -LiteralPath $appExe).PSIsContainer) {
        throw 'AppExePath must be tianruo-desktop.exe inside InstallDir.'
    }

    $installerDir = [IO.Path]::GetDirectoryName($installer)
    $cleanupFiles = @($installer)
    foreach ($cacheFile in $CacheFiles) {
        $resolvedCacheFile = (Resolve-Path -LiteralPath $cacheFile -ErrorAction Stop).Path
        if (-not $resolvedCacheFile.StartsWith(($installerDir.TrimEnd('\') + '\'), [StringComparison]::OrdinalIgnoreCase) -or
            (Get-Item -LiteralPath $resolvedCacheFile).PSIsContainer) {
            throw 'CacheFiles must be files in the downloaded installer directory.'
        }
        $cleanupFiles += $resolvedCacheFile
    }

    $desktopProcess = Get-Process -Id $DesktopPid -ErrorAction SilentlyContinue
    if ($null -ne $desktopProcess) {
        $desktopProcess.WaitForExit()
    }

    $process = Start-Process -FilePath $installer -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/DIR=`"$($installRoot.TrimEnd('\'))`"") -Wait -PassThru
    $installSucceeded = ($process.ExitCode -eq 0)
}
finally {
    foreach ($file in $cleanupFiles | Select-Object -Unique) {
        Remove-Item -LiteralPath $file -Force -ErrorAction SilentlyContinue
    }
}

if ($installSucceeded) {
    Start-Process -FilePath $appExe
} else {
    exit 1
}
