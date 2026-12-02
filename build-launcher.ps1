<#
.SYNOPSIS
    Builds standalone HorizonOffline.exe using PyInstaller (windowed, no console popup).
#>
[CmdletBinding()]
param(
    [switch]$Clean
)

$ErrorActionPreference = "Stop"

$repo = $PSScriptRoot
Push-Location $repo
try {
    if ($Clean) {
        Remove-Item -Recurse -Force "build","dist","HorizonOffline.spec" -ErrorAction SilentlyContinue
    }
    python -m unittest discover -s tests -v
    if ($LASTEXITCODE -ne 0) {
        throw "Unit tests failed with exit code $LASTEXITCODE"
    }

    pyinstaller `
        --noconfirm `
        --clean `
        --onefile `
        --windowed `
        --name "HorizonOffline" `
        "main.py"
    if ($LASTEXITCODE -ne 0) {
        throw "PyInstaller failed with exit code $LASTEXITCODE"
    }

    $exe = Join-Path $repo "dist\HorizonOffline.exe"
    Write-Host "Built: $exe"
} finally {
    Pop-Location
}
