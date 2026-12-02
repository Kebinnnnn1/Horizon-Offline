<#
.SYNOPSIS
    Builds an offline Horizon developer SDK from a local Horizon source checkout using
    Horizon Launcher's pinned Rust GNU toolchain, and registers HORIZON_LAUNCHER_DEVELOPER_SDK.

.DESCRIPTION
    Allows compiling Horizon native mods completely offline without fetching SDK archives
    from GitHub Releases.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$HorizonCheckout,

    [string]$LauncherExe = "",
    [string]$SdkOutputDir = "",
    [switch]$AllowWarnings
)

$ErrorActionPreference = "Stop"

$checkout = (Resolve-Path $HorizonCheckout).Path
$prebuiltScript = Join-Path $checkout "tools\prebuilt_game.py"
if (-not (Test-Path $prebuiltScript)) {
    throw "Not a valid Horizon checkout (missing tools\prebuilt_game.py): $checkout"
}

$launcherData = Join-Path $env:APPDATA "horizon-launcher"
$rustRoot = Join-Path $launcherData "rust"

# Locate or install the launcher's pinned Rust GNU toolchain.
$toolchainDir = Get-ChildItem -Path $rustRoot -Directory -Filter "*-x86_64-pc-windows-gnu" -ErrorAction SilentlyContinue |
    Sort-Object Name -Descending |
    Select-Object -First 1

if (-not $toolchainDir) {
    if (-not $LauncherExe) {
        $LauncherExe = Join-Path $env:LOCALAPPDATA "Programs\HorizonLauncher\horizon-launcher.exe"
    }
    if (-not (Test-Path $LauncherExe)) {
        throw "Launcher Rust toolchain not installed and horizon-launcher.exe not found at $LauncherExe. Run 'horizon-launcher rust install' first."
    }
    Write-Host "Installing Horizon Launcher's pinned Rust toolchain..."
    (& $LauncherExe rust install 2>&1 | Out-String).Trim() | Write-Host
    $toolchainDir = Get-ChildItem -Path $rustRoot -Directory -Filter "*-x86_64-pc-windows-gnu" -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending |
        Select-Object -First 1
    if (-not $toolchainDir) {
        throw "Failed to locate installed Rust GNU toolchain under $rustRoot."
    }
}

$headShort = (& git -C $checkout rev-parse --short=8 HEAD).Trim()
if (-not $SdkOutputDir) {
    $SdkOutputDir = Join-Path $launcherData "developer-sdk-$headShort"
}

$rustBin = Join-Path $toolchainDir.FullName "bin"
$mingwBin = Join-Path $toolchainDir.FullName "mingw64\bin"
$env:PATH = "$rustBin;$mingwBin;$env:PATH"
$env:RUSTC = Join-Path $rustBin "rustc.exe"
$env:CARGO = Join-Path $rustBin "cargo.exe"

Write-Host "Building offline developer SDK for commit $headShort..."
Write-Host "  Toolchain : $($toolchainDir.FullName)"
Write-Host "  Output    : $SdkOutputDir"

$patched = $false
if ($AllowWarnings) {
    $content = Get-Content -Raw -Path $prebuiltScript
    if ($content -match 'flags \+ " -D warnings"') {
        $content.Replace('flags + " -D warnings"', 'flags') | Set-Content -Path $prebuiltScript -NoNewline
        $patched = $true
    }
}

Push-Location $checkout
try {
    & python $prebuiltScript build $SdkOutputDir
    if ($LASTEXITCODE -ne 0) {
        throw "prebuilt_game.py build failed with exit code $LASTEXITCODE"
    }
} finally {
    if ($patched) {
        & git -C $checkout checkout -- tools/prebuilt_game.py
    }
    Pop-Location
}

[Environment]::SetEnvironmentVariable("HORIZON_LAUNCHER_DEVELOPER_SDK", $SdkOutputDir, "User")
$env:HORIZON_LAUNCHER_DEVELOPER_SDK = $SdkOutputDir
Write-Host "[OK] Built offline developer SDK and set HORIZON_LAUNCHER_DEVELOPER_SDK = $SdkOutputDir"
