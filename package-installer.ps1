<#
.SYNOPSIS
    Builds the native Rust HorizonOffline.exe, stages the Horizon Rust engine runtime
    (horizon-client.exe, horizon-prepare.exe, exporters, horizon-wasm-std.wasm, LGPL licenses),
    exports dist\horizon-engine-windows-x64.zip, and compiles the all-in-one Inno Setup installer
    if Inno Setup 6 is installed.

.DESCRIPTION
    Zero copyrighted Mojang/Minecraft files are staged or bundled. The resulting installer ships
    only the native Rust launcher + Horizon's LGPL-3.0 engine runtime; players pull vanilla
    Minecraft files straight from Mojang's official endpoints inside the launcher.
#>
[CmdletBinding()]
param(
    [string]$Version = "0.1.0",
    [string]$HorizonEngineDir = "",
    [switch]$SkipEngineZip,
    [switch]$SkipInno
)

$ErrorActionPreference = "Stop"
$repo = $PSScriptRoot

function Resolve-EngineDir {
    param([string]$Explicit)
    if ($Explicit -and (Test-Path $Explicit)) {
        return (Resolve-Path $Explicit).Path
    }
    $versionsRoot = Join-Path $env:APPDATA "horizon-launcher\versions"
    if (Test-Path $versionsRoot) {
        $dev = Get-ChildItem -Path $versionsRoot -Directory -Filter "developer-*" |
            Sort-Object LastWriteTime -Descending |
            Select-Object -First 1
        if ($dev -and (Test-Path (Join-Path $dev.FullName "horizon-client.exe"))) {
            return $dev.FullName
        }
        $any = Get-ChildItem -Path $versionsRoot -Directory |
            Where-Object { -not $_.Name.StartsWith(".") -and -not $_.Name.StartsWith("native-") -and (Test-Path (Join-Path $_.FullName "horizon-client.exe")) } |
            Sort-Object LastWriteTime -Descending |
            Select-Object -First 1
        if ($any) { return $any.FullName }
    }
    return $null
}

Push-Location $repo
try {
    Write-Host "=== 1. Running Rust unit tests ==="
    cargo test
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed with exit code $LASTEXITCODE" }

    Write-Host "=== 2. Building native Rust HorizonOffline.exe (--release) ==="
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }

    $launcherExe = Join-Path $repo "target\release\HorizonOffline.exe"
    if (-not (Test-Path $launcherExe)) {
        throw "Expected launcher executable missing: $launcherExe"
    }
    $distDir = Join-Path $repo "dist"
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null
    Copy-Item -Force $launcherExe (Join-Path $distDir "HorizonOffline.exe")
    Write-Host "[OK] Built native launcher: $distDir\HorizonOffline.exe"

    Write-Host "=== 3. Staging Horizon Rust engine runtime ==="
    $engineSrc = Resolve-EngineDir -Explicit $HorizonEngineDir
    $payloadDir = Join-Path $repo "installer\payload"
    $payloadHorizon = Join-Path $payloadDir "horizon"
    Remove-Item -Recurse -Force $payloadDir -ErrorAction SilentlyContinue

    $haveEngine = $false
    if ($engineSrc) {
        Write-Host "Staging engine from: $engineSrc"
        New-Item -ItemType Directory -Force -Path $payloadHorizon | Out-Null

        $filesToCopy = @(
            "horizon-client.exe",
            "horizon-prepare.exe",
            "horizon-ctl.exe",
            "horizon-server.exe",
            "horizon-wasm-std.wasm",
            "research-lock.json",
            "LICENSE",
            "PLAY.txt",
            "dxcompiler.dll",
            "DXC-LICENSE-LLVM.txt",
            "DXC-LICENSE-MS.txt",
            "DXC-NOTICE.txt"
        )
        foreach ($f in $filesToCopy) {
            $src = Join-Path $engineSrc $f
            if (Test-Path $src) {
                Copy-Item -Force $src (Join-Path $payloadHorizon $f)
            }
        }
        foreach ($d in @("crates", "exporters", "LICENSES", "mods")) {
            $src = Join-Path $engineSrc $d
            if (Test-Path $src) {
                Copy-Item -Recurse -Force $src (Join-Path $payloadHorizon $d)
            }
        }

        # Pull dxcompiler.dll from an installed nightly if the developer base didn't copy it.
        if (-not (Test-Path (Join-Path $payloadHorizon "dxcompiler.dll"))) {
            $versionsRoot = Join-Path $env:APPDATA "horizon-launcher\versions"
            if (Test-Path $versionsRoot) {
                $dxc = Get-ChildItem -Path $versionsRoot -Recurse -Depth 2 -Filter "dxcompiler.dll" -ErrorAction SilentlyContinue | Select-Object -First 1
                if ($dxc) {
                    $dxcDir = $dxc.DirectoryName
                    foreach ($f in @("dxcompiler.dll", "DXC-LICENSE-LLVM.txt", "DXC-LICENSE-MS.txt", "DXC-NOTICE.txt")) {
                        $src = Join-Path $dxcDir $f
                        if (Test-Path $src) {
                            Copy-Item -Force $src (Join-Path $payloadHorizon $f)
                        }
                    }
                }
            }
        }

        $haveEngine = Test-Path (Join-Path $payloadHorizon "horizon-client.exe")
        if ($haveEngine -and -not $SkipEngineZip) {
            $zipPath = Join-Path $distDir "horizon-engine-windows-x64.zip"
            Remove-Item -Force $zipPath -ErrorAction SilentlyContinue
            Write-Host "Creating reusable engine archive: $zipPath ..."
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            [System.IO.Compression.ZipFile]::CreateFromDirectory($payloadHorizon, $zipPath, [System.IO.Compression.CompressionLevel]::Optimal, $false)
            $zipSizeMb = [Math]::Round((Get-Item $zipPath).Length / 1MB, 1)
            Write-Host "[OK] Created $zipPath ($zipSizeMb MB) — upload this to GitHub Releases or Azure Blob Storage and set HORIZON_ENGINE_URL for CI releases."
        }
    } else {
        Write-Warning "No Horizon engine build found. Pass -HorizonEngineDir <path> to bundle horizon-client.exe."
    }

    if (-not $SkipInno) {
        $iscc = "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
        if (Test-Path $iscc) {
            Write-Host "=== 4. Compiling Inno Setup installer ==="
            $isccArgs = @("/DAppVersion=$Version")
            if ($haveEngine) {
                $isccArgs += "/DPayloadDir=$payloadHorizon"
            }
            $isccArgs += (Join-Path $repo "installer\Horizon-Offline.iss")
            & $iscc @isccArgs
            if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }

            $setupExe = Join-Path $repo "installer\Output\Horizon-Offline-Setup-$Version.exe"
            $hash = (Get-FileHash -Algorithm SHA256 -Path $setupExe).Hash.ToLowerInvariant()
            "$hash  $(Split-Path -Leaf $setupExe)" | Set-Content -Path (Join-Path $repo "installer\Output\SHA256SUMS.txt") -Encoding ASCII
            Write-Host "[OK] Built installer: $setupExe"
        } else {
            Write-Host "[INFO] Inno Setup 6 not installed locally ($iscc). Push a v* tag to compile the installer on GitHub Actions."
        }
    }
} finally {
    Pop-Location
}
