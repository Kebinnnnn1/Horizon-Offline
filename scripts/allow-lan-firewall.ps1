<#
.SYNOPSIS
    Configures Windows Defender Firewall inbound rules for Horizon Offline LAN multiplayer.

.DESCRIPTION
    Allows `horizon-client.exe` (both bundled `{app}\horizon` and downloaded
    `%APPDATA%\horizon-offline\engine`, plus any optional custom path) and UDP port 4445
    (Minecraft/Horizon LAN multicast discovery on 224.0.2.60:4445) across all network profiles
    (Private, Public, Domain). Self-elevates via UAC only if not already running as Administrator.
#>
[CmdletBinding()]
param(
    [string]$AppDir = "",
    [string]$ExtraClientExe = "",
    [switch]$Elevated
)

$ErrorActionPreference = "Stop"

function Test-IsAdmin {
    $id = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($id)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not (Test-IsAdmin)) {
    if ($Elevated) {
        Write-Error "Administrator privileges are required to add Windows Firewall rules."
        exit 1
    }
    $argList = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File", "`"$PSCommandPath`"", "-Elevated")
    if ($AppDir) { $argList += @("-AppDir", "`"$AppDir`"") }
    if ($ExtraClientExe) { $argList += @("-ExtraClientExe", "`"$ExtraClientExe`"") }
    $proc = Start-Process -FilePath "powershell.exe" -ArgumentList $argList -Verb RunAs -WindowStyle Hidden -Wait -PassThru
    exit $proc.ExitCode
}

if (-not $AppDir) {
    $AppDir = Split-Path -Parent $PSScriptRoot
}

$targets = New-Object System.Collections.Generic.List[string]
$bundled = Join-Path $AppDir "horizon\horizon-client.exe"
$targets.Add($bundled)

if ($env:APPDATA) {
    $engineExe = Join-Path $env:APPDATA "horizon-offline\engine\horizon-client.exe"
    if ($targets -notcontains $engineExe) {
        $targets.Add($engineExe)
    }
}
if ($ExtraClientExe -and ($targets -notcontains $ExtraClientExe)) {
    $targets.Add($ExtraClientExe)
}

# Remove any older Horizon Offline LAN rules so re-running stays clean.
foreach ($ruleName in @(
    "Horizon Offline LAN (Bundled)",
    "Horizon Offline LAN (Engine)",
    "Horizon Offline LAN (Custom)",
    "Horizon Offline LAN Discovery (UDP 4445)",
    "Horizon Offline LAN Mod Sync (TCP 4446)",
    "Horizon Offline LAN Mod Sync (UDP 4446)"
)) {
    & netsh advfirewall firewall delete rule name="$ruleName" | Out-Null
}

$labels = @("Horizon Offline LAN (Bundled)", "Horizon Offline LAN (Engine)", "Horizon Offline LAN (Custom)")
for ($i = 0; $i -lt $targets.Count; $i++) {
    $exePath = $targets[$i]
    $label = if ($i -lt $labels.Count) { $labels[$i] } else { "Horizon Offline LAN (Custom)" }
    & netsh advfirewall firewall add rule name="$label" dir=in action=allow program="$exePath" enable=yes profile=any | Out-Null
}

& netsh advfirewall firewall add rule name="Horizon Offline LAN Discovery (UDP 4445)" dir=in action=allow protocol=UDP localport=4445 enable=yes profile=any | Out-Null
& netsh advfirewall firewall add rule name="Horizon Offline LAN Mod Sync (TCP 4446)" dir=in action=allow protocol=TCP localport=4446 enable=yes profile=any | Out-Null
& netsh advfirewall firewall add rule name="Horizon Offline LAN Mod Sync (UDP 4446)" dir=in action=allow protocol=UDP localport=4446 enable=yes profile=any | Out-Null

Write-Output "[OK] Windows Firewall configured for Horizon Offline LAN multiplayer."
exit 0
