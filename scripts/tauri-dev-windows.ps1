[CmdletBinding(SupportsShouldProcess)]
param([switch]$CleanOnly)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Split-Path -Parent $PSScriptRoot)).ProviderPath
$debug = Join-Path $root 'target\debug'
$deps = Join-Path $debug 'deps'

function Clear-DebugDependencies {
    if (-not (Test-Path -LiteralPath $deps)) { return }
    $resolved = (Resolve-Path -LiteralPath $deps).ProviderPath
    if ($resolved -ne $deps -or -not $resolved.StartsWith($root + '\', [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Unexpected debug dependencies path; cleanup stopped.'
    }
    foreach ($dir in @($root, (Join-Path $root 'target'), $debug, $deps)) {
        $entry = Get-Item -LiteralPath $dir -Force
        if (-not $entry.PSIsContainer -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Unexpected folder type at $dir; cleanup stopped."
        }
    }
    $lockPath = Join-Path $debug '.cargo-lock'
    if (Test-Path -LiteralPath $lockPath) {
        $entry = Get-Item -LiteralPath $lockPath -Force
        if ($entry.PSIsContainer -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Unexpected Cargo lock type; cleanup stopped.'
        }
    }
    if (-not $PSCmdlet.ShouldProcess($resolved, 'Remove previous debug build dependencies')) { return }
    try {
        # Open exclusively before inspecting or removing files; an active Cargo build
        # holds its own handle. Do not stop other builds or remove their lock.
        $lock = [IO.File]::Open($lockPath, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
    } catch [IO.IOException] {
        Write-Warning 'Cargo is using this build directory. Skipped debug cleanup.'
        return
    }
    try {
        if (Get-ChildItem -LiteralPath $resolved -Force -Recurse -Attributes ReparsePoint | Select-Object -First 1) {
            throw 'Unexpected link inside debug dependencies; cleanup stopped.'
        }
        Remove-Item -LiteralPath $resolved -Recurse -Force
        Write-Host 'Removed previous CrabLogic debug dependencies.'
    } finally {
        $lock.Dispose()
    }
}

# Keep Cargo dependencies on a regular launch. Use -CleanOnly to reclaim disk space.
if ($CleanOnly) { Clear-DebugDependencies }
if (-not $CleanOnly -and -not $WhatIfPreference) {
    Push-Location -LiteralPath (Join-Path $root 'ui')
    try {
        & npm.cmd run dev
        exit $LASTEXITCODE
    } finally {
        Pop-Location
    }
}
