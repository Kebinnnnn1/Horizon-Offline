<#
.SYNOPSIS
    Downloads an official vanilla Minecraft version (client JAR, optional server JAR,
    Windows libraries, and asset objects) directly from Mojang's official Piston Meta
    and Resources CDN endpoints, verifying every file by SHA-1.

.DESCRIPTION
    Uses only Mojang's official endpoints:
      - Master manifest : https://piston-meta.mojang.com/mc/game/version_manifest_v2.json
      - Version JSON    : <version entry url> (SHA-1 verified)
      - Client/Server   : downloads.client / downloads.server (SHA-1 verified)
      - Libraries       : OS-filtered Windows x64 libraries from version JSON (SHA-1 verified)
      - Assets          : https://resources.download.minecraft.net/<first2>/<sha1> (SHA-1 verified)

    Saves files in standard Minecraft layout (`versions/`, `libraries/`, `assets/`) so
    `horizon-prepare --minecraft-dir <OutDir>` can read them directly.

.EXAMPLE
    .\scripts\fetch-minecraft.ps1 -ListVersions -Type release
.EXAMPLE
    .\scripts\fetch-minecraft.ps1 -Version 26.3 -IncludeServer -OutDir "$env:APPDATA\horizon-launcher\minecraft-26.3"
#>
[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$OutDir = "",
    [switch]$IncludeServer,
    [switch]$NoAssets,
    [switch]$ListVersions,
    [ValidateSet("release", "snapshot", "all")]
    [string]$Type = "release",
    [int]$Limit = 25,
    [ValidateRange(1, 32)]
    [int]$Jobs = 12
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$ManifestUrl = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
$ResourcesBaseUrl = "https://resources.download.minecraft.net"

function Get-FileSha1Lower {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) { return $null }
    return (Get-FileHash -Algorithm SHA1 -LiteralPath $Path).Hash.ToLowerInvariant()
}

function Invoke-VerifiedDownload {
    param(
        [string]$Url,
        [string]$DestPath,
        [string]$ExpectedSha1 = "",
        [long]$ExpectedSize = -1,
        [int]$Retries = 3
    )

    $expected = $ExpectedSha1.ToLowerInvariant()
    if (Test-Path -LiteralPath $DestPath) {
        $sizeOk = ($ExpectedSize -lt 0) -or ((Get-Item -LiteralPath $DestPath).Length -eq $ExpectedSize)
        if ($sizeOk) {
            if (-not $expected) { return $false }
            if ((Get-FileSha1Lower -Path $DestPath) -eq $expected) {
                return $false
            }
        }
    }

    $parent = Split-Path -Parent $DestPath
    if ($parent -and -not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Force -Path $parent | Out-Null
    }

    $tmp = "$DestPath.tmp.$([Guid]::NewGuid().ToString('N'))"
    for ($attempt = 1; $attempt -le $Retries; $attempt++) {
        try {
            $wc = New-Object System.Net.WebClient
            try {
                $wc.Headers.Add("User-Agent", "Horizon-Offline/1.0")
                $wc.DownloadFile($Url, $tmp)
            } finally {
                $wc.Dispose()
            }

            if ($expected) {
                $actual = Get-FileSha1Lower -Path $tmp
                if ($actual -ne $expected) {
                    throw "SHA-1 mismatch for $Url (expected $expected, got $actual)"
                }
            }

            Move-Item -Force -LiteralPath $tmp -Destination $DestPath
            return $true
        } catch {
            if (Test-Path -LiteralPath $tmp) {
                Remove-Item -Force -LiteralPath $tmp -ErrorAction SilentlyContinue
            }
            if ($attempt -eq $Retries) {
                throw "Failed to download $Url after $Retries attempts: $($_.Exception.Message)"
            }
            Start-Sleep -Milliseconds (400 * $attempt)
        }
    }
    return $false
}

function Test-LibraryAllowedWindows {
    param($Library)
    if ($null -eq $Library.PSObject.Properties["rules"] -or $null -eq $Library.rules) {
        return $true
    }
    $allowed = $false
    foreach ($rule in $Library.rules) {
        if ($null -ne $rule.PSObject.Properties["features"] -and $null -ne $rule.features) {
            continue
        }
        $matchesOs = $true
        if ($null -ne $rule.PSObject.Properties["os"] -and $null -ne $rule.os) {
            if ($null -ne $rule.os.PSObject.Properties["name"] -and $rule.os.name -and $rule.os.name -ne "windows") {
                $matchesOs = $false
            }
            if ($null -ne $rule.os.PSObject.Properties["arch"] -and $rule.os.arch) {
                $arch = $rule.os.arch.ToLowerInvariant()
                if ($arch -notin @("x64", "x86_64", "amd64")) {
                    $matchesOs = $false
                }
            }
        }
        if ($matchesOs) {
            $allowed = ($rule.action -eq "allow")
        }
    }
    return $allowed
}

function Invoke-ParallelDownloadBatch {
    param(
        [array]$Items,
        [int]$MaxJobs,
        [string]$Label
    )

    if (-not $Items -or $Items.Count -eq 0) {
        Write-Host "[OK] $Label : 0 items"
        return
    }

    # Pre-filter already valid files quickly on main thread.
    $pending = New-Object System.Collections.Generic.List[object]
    $skipped = 0
    foreach ($item in $Items) {
        $dest = $item.Dest
        if (Test-Path -LiteralPath $dest) {
            $sizeOk = ($item.Size -lt 0) -or ((Get-Item -LiteralPath $dest).Length -eq $item.Size)
            if ($sizeOk -and (-not $item.Sha1 -or (Get-FileSha1Lower -Path $dest) -eq $item.Sha1)) {
                $skipped++
                continue
            }
        }
        $parent = Split-Path -Parent $dest
        if ($parent -and -not (Test-Path -LiteralPath $parent)) {
            New-Item -ItemType Directory -Force -Path $parent | Out-Null
        }
        $pending.Add($item)
    }

    if ($pending.Count -eq 0) {
        Write-Host "[OK] $Label : all $($Items.Count) file(s) already verified."
        return
    }

    Write-Host "Downloading $($pending.Count) $Label file(s) ($skipped already verified) using $MaxJobs workers..."

    $pool = [System.Management.Automation.Runspaces.RunspaceFactory]::CreateRunspacePool(1, $MaxJobs)
    $pool.Open()

    $workerScript = {
        param($Url, $Dest, $ExpectedSha1)
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        $sha1 = [System.Security.Cryptography.SHA1]::Create()
        $tmp = "$Dest.tmp.$([Guid]::NewGuid().ToString('N'))"
        try {
            for ($attempt = 1; $attempt -le 3; $attempt++) {
                try {
                    $wc = New-Object System.Net.WebClient
                    try {
                        $wc.Headers.Add("User-Agent", "Horizon-Offline/1.0")
                        $wc.DownloadFile($Url, $tmp)
                    } finally {
                        $wc.Dispose()
                    }
                    if ($ExpectedSha1) {
                        $fs = [System.IO.File]::OpenRead($tmp)
                        try {
                            $hashBytes = $sha1.ComputeHash($fs)
                        } finally {
                            $fs.Dispose()
                        }
                        $actual = ([System.BitConverter]::ToString($hashBytes) -replace "-", "").ToLowerInvariant()
                        if ($actual -ne $ExpectedSha1) {
                            throw "SHA-1 mismatch (expected $ExpectedSha1, got $actual)"
                        }
                    }
                    if ([System.IO.File]::Exists($Dest)) {
                        [System.IO.File]::Delete($Dest)
                    }
                    [System.IO.File]::Move($tmp, $Dest)
                    return [pscustomobject]@{ Ok = $true; Error = $null; Url = $Url }
                } catch {
                    if ([System.IO.File]::Exists($tmp)) {
                        [System.IO.File]::Delete($tmp)
                    }
                    if ($attempt -eq 3) {
                        return [pscustomobject]@{ Ok = $false; Error = $_.Exception.Message; Url = $Url }
                    }
                    Start-Sleep -Milliseconds (350 * $attempt)
                }
            }
        } finally {
            $sha1.Dispose()
        }
    }

    $handles = New-Object System.Collections.Generic.List[object]
    try {
        foreach ($item in $pending) {
            $ps = [powershell]::Create()
            $ps.RunspacePool = $pool
            [void]$ps.AddScript($workerScript).AddArgument($item.Url).AddArgument($item.Dest).AddArgument($item.Sha1)
            $handles.Add([pscustomobject]@{ Pipe = $ps; Async = $ps.BeginInvoke() })
        }

        $done = 0
        $failures = New-Object System.Collections.Generic.List[string]
        $total = $handles.Count
        $step = [Math]::Max(1, [int]($total / 10))

        foreach ($h in $handles) {
            try {
                $res = $h.Pipe.EndInvoke($h.Async)
                if ($res -and -not $res[0].Ok) {
                    $failures.Add("$($res[0].Url): $($res[0].Error)")
                }
            } catch {
                $failures.Add($_.Exception.Message)
            } finally {
                $h.Pipe.Dispose()
            }
            $done++
            if (($done % $step -eq 0) -or ($done -eq $total)) {
                $pct = [int](($done * 100) / $total)
                Write-Host "  $Label progress: $done / $total ($pct%)"
            }
        }

        if ($failures.Count -gt 0) {
            $sample = ($failures | Select-Object -First 5) -join "`n  "
            throw "$($failures.Count) $Label download(s) failed:`n  $sample"
        }
    } finally {
        $pool.Close()
        $pool.Dispose()
    }

    Write-Host "[OK] $Label : downloaded $($pending.Count), skipped $skipped."
}

# 1. Fetch official Mojang master version manifest.
Write-Host "Fetching Mojang version manifest from $ManifestUrl ..."
$manifest = Invoke-RestMethod -Uri $ManifestUrl -Headers @{ "User-Agent" = "Horizon-Offline/1.0" }

if ($ListVersions) {
    Write-Host "Latest release : $($manifest.latest.release)"
    Write-Host "Latest snapshot: $($manifest.latest.snapshot)"
    Write-Host ""
    $filtered = $manifest.versions | Where-Object { $Type -eq "all" -or $_.type -eq $Type } | Select-Object -First $Limit
    $filtered | Format-Table -AutoSize id, type, releaseTime, sha1
    return
}

if (-not $Version) {
    $Version = $manifest.latest.release
    Write-Host "No -Version specified; using latest release: $Version"
}

$entry = $manifest.versions | Where-Object { $_.id -eq $Version } | Select-Object -First 1
if (-not $entry) {
    throw "Minecraft version '$Version' not found in Mojang's version manifest. Run with -ListVersions to see available IDs."
}

if (-not $OutDir) {
    $OutDir = Join-Path $env:APPDATA "horizon-launcher\minecraft"
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path

Write-Host "Target version : $($entry.id) ($($entry.type))"
Write-Host "Output folder  : $OutDir"

# 2. Download & verify <version>.json
$versionDir = Join-Path $OutDir "versions\$Version"
$versionJsonPath = Join-Path $versionDir "$Version.json"
$dlMeta = Invoke-VerifiedDownload -Url $entry.url -DestPath $versionJsonPath -ExpectedSha1 $entry.sha1
if ($dlMeta) {
    Write-Host "[OK] Downloaded $versionJsonPath"
} else {
    Write-Host "[OK] Verified existing $versionJsonPath"
}
$meta = Get-Content -Raw -Path $versionJsonPath | ConvertFrom-Json

# 3. Download & verify client JAR (and optional server JAR)
$clientInfo = $meta.downloads.client
if (-not $clientInfo) {
    throw "Version metadata for $Version has no downloads.client entry."
}
$clientJarPath = Join-Path $versionDir "$Version.jar"
$dlClient = Invoke-VerifiedDownload -Url $clientInfo.url -DestPath $clientJarPath -ExpectedSha1 $clientInfo.sha1 -ExpectedSize $clientInfo.size
Write-Host "[OK] Client JAR $(if ($dlClient) { 'downloaded' } else { 'verified' }): $clientJarPath"

if ($IncludeServer) {
    $serverInfo = $meta.downloads.server
    if ($serverInfo) {
        $serverJarPath = Join-Path $versionDir "server.jar"
        $dlServer = Invoke-VerifiedDownload -Url $serverInfo.url -DestPath $serverJarPath -ExpectedSha1 $serverInfo.sha1 -ExpectedSize $serverInfo.size
        Write-Host "[OK] Server JAR $(if ($dlServer) { 'downloaded' } else { 'verified' }): $serverJarPath"
    } else {
        Write-Warning "Version $Version does not publish a downloads.server entry."
    }
}

# 4. Collect & download OS-filtered Windows x64 libraries
$libItems = New-Object System.Collections.Generic.List[object]
$seenLibs = New-Object System.Collections.Generic.HashSet[string]
$libsRoot = Join-Path $OutDir "libraries"

foreach ($lib in $meta.libraries) {
    if (-not (Test-LibraryAllowedWindows -Library $lib)) {
        continue
    }
    if ($null -eq $lib.PSObject.Properties["downloads"] -or $null -eq $lib.downloads) {
        continue
    }
    if ($null -ne $lib.downloads.PSObject.Properties["artifact"] -and $null -ne $lib.downloads.artifact) {
        $art = $lib.downloads.artifact
        $rel = $art.path -replace "/", "\"
        $dest = Join-Path $libsRoot $rel
        if ($seenLibs.Add($dest.ToLowerInvariant())) {
            $libItems.Add([pscustomobject]@{
                Url  = $art.url
                Dest = $dest
                Sha1 = $art.sha1.ToLowerInvariant()
                Size = [long]$art.size
            })
        }
    }
    if ($null -ne $lib.downloads.PSObject.Properties["classifiers"] -and $null -ne $lib.downloads.classifiers) {
        foreach ($key in @("natives-windows", "natives-windows-64")) {
            $prop = $lib.downloads.classifiers.PSObject.Properties[$key]
            if ($prop -and $prop.Value) {
                $nat = $prop.Value
                $rel = $nat.path -replace "/", "\"
                $dest = Join-Path $libsRoot $rel
                if ($seenLibs.Add($dest.ToLowerInvariant())) {
                    $libItems.Add([pscustomobject]@{
                        Url  = $nat.url
                        Dest = $dest
                        Sha1 = $nat.sha1.ToLowerInvariant()
                        Size = [long]$nat.size
                    })
                }
            }
        }
    }
}

Invoke-ParallelDownloadBatch -Items $libItems.ToArray() -MaxJobs $Jobs -Label "libraries"

# 5. Download asset index and objects (unless -NoAssets)
if (-not $NoAssets) {
    $assetIndex = $meta.assetIndex
    if (-not $assetIndex) {
        throw "Version metadata for $Version has no assetIndex."
    }
    $indexPath = Join-Path $OutDir "assets\indexes\$($assetIndex.id).json"
    $dlIndex = Invoke-VerifiedDownload -Url $assetIndex.url -DestPath $indexPath -ExpectedSha1 $assetIndex.sha1 -ExpectedSize $assetIndex.size
    Write-Host "[OK] Asset index $($assetIndex.id) $(if ($dlIndex) { 'downloaded' } else { 'verified' }): $indexPath"

    $indexJson = Get-Content -Raw -Path $indexPath | ConvertFrom-Json
    $objectsRoot = Join-Path $OutDir "assets\objects"
    $assetItems = New-Object System.Collections.Generic.List[object]
    $seenHashes = New-Object System.Collections.Generic.HashSet[string]

    foreach ($prop in $indexJson.objects.PSObject.Properties) {
        $obj = $prop.Value
        $hash = $obj.hash.ToLowerInvariant()
        if ($seenHashes.Add($hash)) {
            $prefix = $hash.Substring(0, 2)
            $assetItems.Add([pscustomobject]@{
                Url  = "$ResourcesBaseUrl/$prefix/$hash"
                Dest = Join-Path $objectsRoot "$prefix\$hash"
                Sha1 = $hash
                Size = [long]$obj.size
            })
        }
    }

    Invoke-ParallelDownloadBatch -Items $assetItems.ToArray() -MaxJobs $Jobs -Label "assets"
}

Write-Host ""
Write-Host "Done! Vanilla Minecraft $Version is ready in: $OutDir"
Write-Host "You can pass this directory to Horizon with: horizon-prepare --prepare --minecraft-dir `"$OutDir`""
