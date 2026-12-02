<#
.SYNOPSIS
    Ensures Horizon Launcher offline mode is enabled and starts horizon-launcher.exe.
#>
[CmdletBinding()]
param(
    [string]$LauncherExe = "",
    [string]$OfflineName = "",
    [switch]$PlayDirectly,
    [string]$Instance = "horizon"
)

$ErrorActionPreference = "Stop"

& (Join-Path $PSScriptRoot "setup-offline.ps1") -LauncherExe $LauncherExe -OfflineName $OfflineName -Silent

$candidates = @()
if ($LauncherExe) { $candidates += $LauncherExe }
$candidates += @(
    (Join-Path $PSScriptRoot "..\horizon-launcher.exe"),
    (Join-Path $env:LOCALAPPDATA "Programs\HorizonLauncher\horizon-launcher.exe"),
    (Join-Path $env:LOCALAPPDATA "Programs\Horizon-Offline\horizon-launcher.exe")
)

$exe = $null
foreach ($c in $candidates) {
    if ($c -and (Test-Path $c)) {
        $exe = (Resolve-Path $c).Path
        break
    }
}

if (-not $exe) {
    throw "horizon-launcher.exe not found. Install Horizon Launcher or place horizon-launcher.exe in $env:LOCALAPPDATA\Programs\HorizonLauncher\"
}

if ($PlayDirectly) {
    Start-Process -FilePath $exe -ArgumentList @("play", "--instance", $Instance) -WorkingDirectory (Split-Path $exe)
} else {
    Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe)
}
