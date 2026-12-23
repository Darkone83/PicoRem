# PicoRem Studio native Windows build. Run from any directory.
[CmdletBinding()]
param(
    [ValidateSet('Debug','Release')]
    [string]$Configuration = 'Release',
    [switch]$Deploy
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Root = $PSScriptRoot
$Target = 'x86_64-pc-windows-msvc'
$Toolchain = 'stable-x86_64-pc-windows-msvc'
if ($env:OS -ne 'Windows_NT') { throw 'This deployment script targets Windows x64. Use cargo build --locked on Linux.' }
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw 'Rust is missing. Install rustup from https://rustup.rs/ using the MSVC toolchain; reopen PowerShell. Install Visual Studio Build Tools with Desktop development with C++ and Windows SDK.'
}
function Invoke-Cargo {
    & cargo "+$Toolchain" @args
    if ($LASTEXITCODE -ne 0) { throw "Cargo failed (exit $LASTEXITCODE)." }
}
# Cargo's archive writer creates and removes temporary files/directories.
# Keep those operations out of Dropbox (and other sync roots). Isolate the
# cache per checkout so multiple clones cannot collide.
$LocalAppData = [Environment]::GetFolderPath('LocalApplicationData')
if ([string]::IsNullOrWhiteSpace($LocalAppData)) { throw 'Local application data directory is unavailable.' }
$Hasher = [System.Security.Cryptography.SHA256]::Create()
try {
    $Bytes = [System.Text.Encoding]::UTF8.GetBytes([System.IO.Path]::GetFullPath($Root).ToUpperInvariant())
    $Hash = [System.BitConverter]::ToString($Hasher.ComputeHash($Bytes)).Replace('-', '').Substring(0, 16)
} finally {
    $Hasher.Dispose()
}
$BuildCache = Join-Path $LocalAppData "PicoRem\Studio\BuildCache\$Hash"
New-Item -ItemType Directory -Path $BuildCache -Force | Out-Null
$PreviousCargoTarget = [Environment]::GetEnvironmentVariable('CARGO_TARGET_DIR', 'Process')
Push-Location $Root
try {
    [Environment]::SetEnvironmentVariable('CARGO_TARGET_DIR', $BuildCache, 'Process')
    Write-Host "Local Cargo build cache: $BuildCache" -ForegroundColor Cyan
    Write-Host 'PicoRem Studio — Windows x64' -ForegroundColor Magenta
    Invoke-Cargo '--version'
    if ($Configuration -eq 'Release') {
        Invoke-Cargo 'build' '--locked' '--release' '--target' $Target
        $Profile = 'release'
    } else {
        Invoke-Cargo 'build' '--locked' '--target' $Target
        $Profile = 'debug'
    }
    $Exe = Join-Path $BuildCache "$Target\$Profile\picorem-studio.exe"
    if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { throw "Expected executable not found: $Exe" }
    Write-Host "Built: $Exe" -ForegroundColor Green
    if ($Deploy) {
        $Destination = Join-Path $Root 'dist\PicoRem-Studio'
        New-Item -ItemType Directory -Path $Destination -Force | Out-Null
        # Do not remove the user's workspace, IR catalog, or existing projects.
        Copy-Item -LiteralPath $Exe -Destination (Join-Path $Destination 'PicoRem-Studio.exe') -Force
        $CliExe = Join-Path $BuildCache "$Target\$Profile\picorem-cli.exe"
        if (-not (Test-Path -LiteralPath $CliExe -PathType Leaf)) { throw "Expected console executable not found: $CliExe" }
        Copy-Item -LiteralPath $CliExe -Destination (Join-Path $Destination 'PicoRem-CLI.exe') -Force
        foreach ($Item in @('assets','examples','README.md')) {
            Copy-Item -LiteralPath (Join-Path $Root $Item) -Destination $Destination -Recurse -Force
        }
        $RepoRoot = Split-Path -Parent $Root
        foreach ($Item in @('LICENSE','third-party-licenses')) {
            $Source = Join-Path $RepoRoot $Item
            if (Test-Path -LiteralPath $Source) {
                Copy-Item -LiteralPath $Source -Destination $Destination -Recurse -Force
            }
        }
        New-Item -ItemType Directory -Path (Join-Path $Destination 'workspace') -Force | Out-Null
        Write-Host "Portable deployment: $Destination" -ForegroundColor Green
        Write-Host ('Launch: & "' + (Join-Path $Destination 'PicoRem-Studio.exe') + '"')
    }
} finally {
    [Environment]::SetEnvironmentVariable('CARGO_TARGET_DIR', $PreviousCargoTarget, 'Process')
    Pop-Location
}
