<#
.SYNOPSIS
    Configures the official Horizon Launcher for offline play and optional local developer builds.

.DESCRIPTION
    - Enables `"dev_offline": true` in `%APPDATA%\horizon-launcher\settings.json`.
    - Optionally sets a custom offline player name via `horizon-launcher account offline`.
    - Optionally links an existing offline developer SDK directory via the user
      `HORIZON_LAUNCHER_DEVELOPER_SDK` environment variable.
    - Optionally migrates worlds, shaders, options, and mods from a legacy game folder
      (e.g. `%USERPROFILE%\horizon-game`) into `%APPDATA%\horizon` without deleting the original.
    - Never downloads, bundles, or redistributes copyrighted Minecraft files; players prepare
      resources from their own local Minecraft 26.3 installation.
#>
[CmdletBinding()]
param(
    [string]$LauncherExe = "",
    [string]$OfflineName = "",
    [string]$DeveloperSdk = "",
    [string]$MigrateGameDir = "",
    [switch]$InstallRustToolchain,
    [switch]$Silent
)

$ErrorActionPreference = "Stop"

function Resolve-LauncherExe {
    param([string]$Explicit)
    if ($Explicit -and (Test-Path $Explicit)) {
        return (Resolve-Path $Explicit).Path
    }
    $candidates = @(
        (Join-Path $PSScriptRoot "..\horizon-launcher.exe"),
        (Join-Path $env:LOCALAPPDATA "Programs\HorizonLauncher\horizon-launcher.exe"),
        (Join-Path $env:LOCALAPPDATA "Programs\Horizon-Offline\horizon-launcher.exe")
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) {
            return (Resolve-Path $c).Path
        }
    }
    $cmd = Get-Command "horizon-launcher.exe" -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    return $null
}

$launcherData = Join-Path $env:APPDATA "horizon-launcher"
$settingsPath = Join-Path $launcherData "settings.json"
New-Item -ItemType Directory -Force -Path $launcherData | Out-Null

# 1. Enable offline mode in settings.json while preserving existing preferences.
if (Test-Path $settingsPath) {
    $raw = Get-Content -Raw -Path $settingsPath
    $settings = $raw | ConvertFrom-Json
} else {
    $settings = [pscustomobject]@{}
}

if ($null -eq $settings.PSObject.Properties["dev_offline"]) {
    $settings | Add-Member -NotePropertyName "dev_offline" -NotePropertyValue $true
} else {
    $settings.dev_offline = $true
}

$settings | ConvertTo-Json -Depth 10 | Set-Content -Path $settingsPath -Encoding UTF8
Write-Host "[OK] Enabled offline play (dev_offline: true) in $settingsPath"

# 2. Persist HORIZON_LAUNCHER_DEVELOPER_SDK if provided or already present.
if (-not $DeveloperSdk) {
    $existingSdk = Get-ChildItem -Path $launcherData -Directory -Filter "developer-sdk-*" -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending |
        Select-Object -First 1
    if ($existingSdk) {
        $DeveloperSdk = $existingSdk.FullName
    }
}
if ($DeveloperSdk -and (Test-Path $DeveloperSdk)) {
    $resolvedSdk = (Resolve-Path $DeveloperSdk).Path
    [Environment]::SetEnvironmentVariable("HORIZON_LAUNCHER_DEVELOPER_SDK", $resolvedSdk, "User")
    $env:HORIZON_LAUNCHER_DEVELOPER_SDK = $resolvedSdk
    Write-Host "[OK] Set user env HORIZON_LAUNCHER_DEVELOPER_SDK = $resolvedSdk"
}

# 3. Optional non-destructive migration from a legacy game folder (worlds, shaders, options, mods).
if ($MigrateGameDir -and (Test-Path $MigrateGameDir)) {
    $instanceDir = Join-Path $env:APPDATA "horizon"
    New-Item -ItemType Directory -Force -Path $instanceDir | Out-Null
    foreach ($dir in @("saves", "shaderpacks", "screenshots", "config", "horizon-mod-data", "horizon-mods", "horizon-native-mods")) {
        $from = Join-Path $MigrateGameDir $dir
        if (Test-Path $from) {
            $to = Join-Path $instanceDir $dir
            & robocopy $from $to /E /MT:8 /R:1 /W:1 /NFL /NDL /NJH /NJS | Out-Null
        }
    }
    foreach ($file in @("options.txt", "horizon-graphics.txt", "horizon-extras.txt", "horizon-player.txt", "horizon-mods.txt", "command_history.txt")) {
        $from = Join-Path $MigrateGameDir $file
        if (Test-Path $from) {
            Copy-Item -Force $from (Join-Path $instanceDir $file)
        }
    }
    Write-Host "[OK] Copied game data from $MigrateGameDir to $instanceDir"
}

# 4. Run optional launcher CLI steps if horizon-launcher.exe is present.
$exe = Resolve-LauncherExe -Explicit $LauncherExe
if ($exe) {
    Write-Host "[OK] Found Horizon Launcher: $exe"
    if ($OfflineName) {
        $out = (& $exe account offline $OfflineName 2>&1 | Out-String).Trim()
        if ($out) { Write-Host $out }
    }
    if ($InstallRustToolchain) {
        Write-Host "Installing Horizon Launcher's pinned Rust toolchain..."
        $out = (& $exe rust install 2>&1 | Out-String).Trim()
        if ($out) { Write-Host $out }
    }
} else {
    Write-Warning "horizon-launcher.exe not found yet. Place horizon-launcher.exe in $env:LOCALAPPDATA\Programs\HorizonLauncher\ or pass -LauncherExe <path>."
}

if (-not $Silent) {
    Write-Host ""
    Write-Host "Horizon Offline setup complete."
}
