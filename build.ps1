#Requires -Version 5.1
<#
.SYNOPSIS
  Build sshm.exe for debug and release, then package a Velopack installer from the release binary

.EXAMPLE
  .\build.ps1
  .\build.ps1 -Dev
  .\build.ps1 -NoPack
  .\build.ps1 -CopyTo ".\dist"
  .\build.ps1 -Runtime win-arm64
  .\build.ps1 -PackOut ".\target\setup" -PackVersion "0.1.0"
  .\build.ps1 -TargetDir "E:\cargo-target" -Clean
#>
[CmdletBinding()]
param(
    # Debug profile only, and skip packaging (do not name this -Debug; it conflicts with CmdletBinding common params). Omit to compile both debug and release.
    [switch]$Dev,
    [string]$TargetDir = "",
    [string]$CopyTo = "",
    [switch]$Clean,
    # Explicitly package (packaging is already the default; kept for older callers)
    [switch]$Pack,
    # Build only; skip the installer package
    [switch]$NoPack,
    # Velopack output directory (default: $TargetDir/setup)
    [string]$PackOut = "",
    # Override packVersion (default: read from Cargo.toml [package] version)
    [string]$PackVersion = "",
    # Velopack / cargo target: win-x64 | win-arm64 (defaults to win-x64 when packaging)
    [string]$Runtime = "",
    # Clear PackOut before packing (prevents delta generation; CI usually downloads first, so leave this off)
    [switch]$CleanPackOut,
    # Extra args passed to vpk pack, e.g. -PackArgs @('--delta','None')
    [string[]]$PackArgs = @()
)

$ErrorActionPreference = "Stop"
# PS7+: prevent cargo/vpk stderr from being treated as terminating errors that abort packaging
if (Test-Path Variable:PSNativeCommandUseErrorActionPreference) {
    $PSNativeCommandUseErrorActionPreference = $false
}
Set-Location $PSScriptRoot

$script:AppName = "sshm"
$script:ExeName = "sshm.exe"
$script:RuntimeTargetMap = @{
    "win-x64"   = "x86_64-pc-windows-msvc"
    "win-arm64" = "aarch64-pc-windows-msvc"
}

function Get-PackageVersion {
    $cargoToml = Join-Path $PSScriptRoot "Cargo.toml"
    $text = Get-Content -Raw -LiteralPath $cargoToml
    if ($text -match '(?ms)\[package\].*?^\s*version\s*=\s*"([^"]+)"') {
        return $Matches[1]
    }
    Write-Error "Could not parse version from Cargo.toml [package]"
}

function Ensure-Vpk {
    if (-not (Get-Command dotnet -ErrorAction SilentlyContinue)) {
        Write-Error "Packaging requires vpk. Install the .NET SDK 8+ from https://dotnet.microsoft.com/download, then run: dotnet tool update -g vpk"
    }
    if (Get-Command vpk -ErrorAction SilentlyContinue) {
        return
    }
    Write-Host "Installing vpk: dotnet tool update -g vpk" -ForegroundColor Yellow
    & dotnet tool update -g vpk
    if ($LASTEXITCODE -ne 0) {
        Write-Error "dotnet tool update -g vpk failed"
    }
    if (-not (Get-Command vpk -ErrorAction SilentlyContinue)) {
        Write-Error "vpk is still unavailable after install. Ensure %USERPROFILE%\.dotnet\tools is on PATH"
    }
}

function Ensure-RustTarget {
    param([Parameter(Mandatory = $true)][string]$Triple)
    $installed = & rustup target list --installed 2>$null
    if ($LASTEXITCODE -ne 0) {
        Write-Error "rustup target list failed"
    }
    if ($installed -contains $Triple) {
        return
    }
    Write-Host "Installing Rust target: $Triple" -ForegroundColor Yellow
    & rustup target add $Triple
    if ($LASTEXITCODE -ne 0) {
        Write-Error "rustup target add $Triple failed"
    }
}

function Get-AppExePath {
    param([Parameter(Mandatory = $true)][ValidateSet("debug", "release")][string]$Profile)
    if ($cargoTarget) {
        return Join-Path $TargetDir "$cargoTarget\$Profile\$script:ExeName"
    }
    return Join-Path $TargetDir "$Profile\$script:ExeName"
}

# Stops processes whose image path is this build output (running sshm locks cargo's link).
function Stop-ProcessesLockingFile {
    param([Parameter(Mandatory = $true)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) {
        return $false
    }
    $full = [System.IO.Path]::GetFullPath($Path)
    $ids = @()
    foreach ($proc in @(Get-Process -Name $script:AppName -ErrorAction SilentlyContinue)) {
        $image = $null
        try {
            $image = $proc.Path
        } catch {
            continue
        }
        if (-not $image) {
            continue
        }
        try {
            if ([System.IO.Path]::GetFullPath($image) -ne $full) {
                continue
            }
        } catch {
            continue
        }
        $ids += $proc.Id
    }
    if ($ids.Count -eq 0) {
        return $false
    }
    foreach ($id in ($ids | Select-Object -Unique)) {
        Write-Host "Stopping process locking build output: PID $id ($full)" -ForegroundColor Yellow
        Stop-Process -Id $id -Force -ErrorAction SilentlyContinue
    }
    Start-Sleep -Milliseconds 400
    return $true
}

function Invoke-AppBuild {
    param([Parameter(Mandatory = $true)][ValidateSet("debug", "release")][string]$Profile)

    $cargoArgs = @("build")
    if ($Profile -eq "release") { $cargoArgs += "--release" }
    if ($cargoTarget) { $cargoArgs += @("--target", $cargoTarget) }

    $built = Get-AppExePath -Profile $Profile
    [void](Stop-ProcessesLockingFile -Path $built)

    Write-Host "Building ${Profile} ..." -ForegroundColor Cyan
    Write-Host "cargo $($cargoArgs -join ' ')" -ForegroundColor Cyan
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        if (Stop-ProcessesLockingFile -Path $built) {
            Write-Host "Retrying ${Profile} build after releasing locked output ..." -ForegroundColor Yellow
            Write-Host "cargo $($cargoArgs -join ' ')" -ForegroundColor Cyan
            & cargo @cargoArgs
        }
        if ($LASTEXITCODE -ne 0) {
            exit $LASTEXITCODE
        }
    }

    if (-not (Test-Path $built)) {
        Write-Error "Build output not found: $built"
    }
    Write-Host "Build succeeded (${Profile}): $built" -ForegroundColor Green
    Write-Host ("Size: {0:N1} MB" -f ((Get-Item $built).Length / 1MB))
    $script:BuiltExes[$Profile] = $built
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Error "cargo was not found. Install Rust from https://rustup.rs/"
}

# Release packs by default; -Dev / -NoPack skip packaging. Explicit -Pack or a set -PackOut forces packing.
# -Dev compiles debug only. Any other build compiles debug and release; the package uses the release binary.
$doPack = -not $Dev -and -not $NoPack
if (-not [string]::IsNullOrWhiteSpace($PackOut)) {
    $doPack = $true
}
if ($Pack) {
    $doPack = $true
}

if ($doPack -and $Dev) {
    Write-Warning "Packaging needs a release build. Compiling both debug and release"
    $Dev = $false
}

if ($doPack -and [string]::IsNullOrWhiteSpace($Runtime)) {
    $Runtime = "win-x64"
}

$cargoTarget = $null
if (-not [string]::IsNullOrWhiteSpace($Runtime)) {
    if (-not $script:RuntimeTargetMap.ContainsKey($Runtime)) {
        Write-Error "Unsupported Runtime: $Runtime (only win-x64 / win-arm64)"
    }
    $cargoTarget = $script:RuntimeTargetMap[$Runtime]
}

if ([string]::IsNullOrWhiteSpace($TargetDir)) {
    $TargetDir = Join-Path $PSScriptRoot "target"
}
$TargetDir = [System.IO.Path]::GetFullPath($TargetDir)

New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null
$env:CARGO_TARGET_DIR = $TargetDir
Remove-Item Env:CARGO_INCREMENTAL -ErrorAction SilentlyContinue

if ($Clean) {
    Write-Host "Cleaning $TargetDir ..." -ForegroundColor Cyan
    Remove-Item -Recurse -Force $TargetDir -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null
}

if ($cargoTarget) {
    Ensure-RustTarget -Triple $cargoTarget
}

Write-Host "CARGO_TARGET_DIR=$TargetDir" -ForegroundColor DarkGray
if ($cargoTarget) {
    Write-Host "CARGO_TARGET=$cargoTarget ($Runtime)" -ForegroundColor DarkGray
}

$script:BuiltExes = @{}
$profiles = if ($Dev) { @("debug") } else { @("debug", "release") }
foreach ($profile in $profiles) {
    Invoke-AppBuild -Profile $profile
}
$exe = if ($script:BuiltExes.ContainsKey("release")) { $script:BuiltExes["release"] } else { $script:BuiltExes["debug"] }

if ($CopyTo) {
    New-Item -ItemType Directory -Force -Path $CopyTo | Out-Null
    $dest = Join-Path $CopyTo $script:ExeName
    Copy-Item -Force $exe $dest
    Write-Host "Copied to: $dest" -ForegroundColor Green
}

if (-not $doPack) {
    exit 0
}

# --- Velopack ---
Ensure-Vpk

if ([string]::IsNullOrWhiteSpace($PackVersion)) {
    $PackVersion = Get-PackageVersion
}
if ([string]::IsNullOrWhiteSpace($PackOut)) {
    $PackOut = Join-Path $TargetDir "setup"
}
$PackOut = [System.IO.Path]::GetFullPath($PackOut)
Write-Host "Velopack output directory: $PackOut" -ForegroundColor Cyan
Write-Host "Velopack Runtime/Channel: $Runtime" -ForegroundColor Cyan

# packTitle sets the launcher filename under the install root ({packTitle}.exe); it must match the mainExe base name
$packId = $script:AppName
$packTitle = $script:AppName
$iconCandidates = @(
    (Join-Path $PSScriptRoot "assets\app-icon\sshm.ico"),
    (Join-Path $PSScriptRoot "assets\sshm.ico"),
    (Join-Path $PSScriptRoot "sshm.ico")
)
$icon = $iconCandidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
$stageDir = Join-Path $TargetDir "velopack-stage\$Runtime"

Write-Host "Preparing pack directory: $stageDir" -ForegroundColor Cyan
if (Test-Path -LiteralPath $stageDir) {
    Remove-Item -Recurse -Force -LiteralPath $stageDir
}
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
Copy-Item -Force -LiteralPath $exe -Destination (Join-Path $stageDir $script:ExeName)

if ($CleanPackOut -and (Test-Path -LiteralPath $PackOut)) {
    Write-Host "Cleaning previous pack output: $PackOut" -ForegroundColor DarkGray
    Remove-Item -Recurse -Force -LiteralPath $PackOut
}
New-Item -ItemType Directory -Force -Path $PackOut | Out-Null

# --yes / --legacyConsole must come before the subcommand (global options); with a TTY, a trailing --yes alone still prompts for y
$vpkArgs = @(
    "--yes",
    "--legacyConsole",
    "pack",
    "--packId", $packId,
    "--packVersion", $PackVersion,
    "--packDir", $stageDir,
    "--mainExe", $script:ExeName,
    "--packTitle", $packTitle,
    "--packAuthors", "emako",
    "--outputDir", $PackOut,
    "--runtime", $Runtime,
    "--channel", $Runtime
)
if ($icon) {
    $vpkArgs += @("--icon", $icon)
} else {
    Write-Host "No sshm.ico found; packing without --icon" -ForegroundColor DarkGray
}
if ($PackArgs.Count -gt 0) {
    $vpkArgs += $PackArgs
}

Write-Host "vpk $($vpkArgs -join ' ')" -ForegroundColor Cyan
& vpk @vpkArgs
if ($LASTEXITCODE -ne 0) {
    exit $LASTEXITCODE
}

Write-Host "Velopack packaging complete: $PackOut" -ForegroundColor Green
Get-ChildItem -LiteralPath $PackOut | Sort-Object Name | ForEach-Object {
    $sizeMb = "{0:N2} MB" -f ($_.Length / 1MB)
    Write-Host ("  {0,-40} {1,10}" -f $_.Name, $sizeMb)
}
