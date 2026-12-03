# Downloads the draft build of the Tauri editor from the GitHub draft release,
# checks its SHA-256 against GitHub's own digest and replaces crablogic-tauri.exe.
# The old exe is kept next to it as crablogic-tauri.exe.bak.
#
# Usage (needs the GitHub CLI `gh`, logged in to an account with access to the repo):
#   powershell -ExecutionPolicy Bypass -File scripts\update-draft-exe.ps1 -Target "C:\CrabLogic-tauri"

param(
    [string]$Target = "$env:USERPROFILE\CrabLogic-tauri",
    [string]$Tag = "draft-shield-fixes",
    [string]$Repo = "phazz1980/CrabLogic",
    [string]$Asset = "CrabLogic-tauri-changed.zip"
)

$ErrorActionPreference = 'Stop'

if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
    throw "GitHub CLI (gh) not found. Install it from https://cli.github.com and run 'gh auth login'."
}
if (-not (Test-Path $Target)) {
    throw "Target folder not found: $Target (pass -Target with the folder that holds crablogic-tauri.exe)."
}

$work = Join-Path $env:TEMP ("crab-update-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    Write-Host "Downloading $Asset from release $Tag ..."
    gh release download $Tag --repo $Repo --pattern $Asset --dir $work --clobber
    if ($LASTEXITCODE -ne 0) { throw "gh release download failed." }
    $zip = Join-Path $work $Asset

    # GitHub publishes the SHA-256 of every asset; the download must match it.
    $release = gh release view $Tag --repo $Repo --json assets | ConvertFrom-Json
    $digest = [string](($release.assets | Where-Object { $_.name -eq $Asset }).digest)
    if (-not $digest) { throw "GitHub gave no SHA-256 for $Asset; nothing was changed." }
    $expected = ($digest -replace '^sha256:', '').ToUpperInvariant()
    $actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToUpperInvariant()
    if ($expected -ne $actual) {
        throw "Checksum mismatch: expected $expected, got $actual. Nothing was changed."
    }
    Write-Host "Checksum OK: $actual"

    $unpacked = Join-Path $work 'unpacked'
    Expand-Archive -Path $zip -DestinationPath $unpacked -Force
    $newExe = Get-ChildItem $unpacked -Recurse -Filter 'crablogic-tauri.exe' | Select-Object -First 1
    if (-not $newExe) { throw "crablogic-tauri.exe is not in the archive." }

    $exe = Join-Path $Target 'crablogic-tauri.exe'

    # Close the editor if it is running, so the file can be replaced.
    Get-Process -Name 'crablogic-tauri' -ErrorAction SilentlyContinue | ForEach-Object {
        Write-Host "Closing running editor (PID $($_.Id)) ..."
        $_ | Stop-Process -Force
        Start-Sleep -Seconds 2
    }

    if (Test-Path $exe) {
        Copy-Item $exe "$exe.bak" -Force
        Write-Host "Previous version saved as $exe.bak"
    }
    Copy-Item $newExe.FullName $exe -Force
    Write-Host "Updated: $exe"
    Write-Host "Starting the editor ..."
    Start-Process -FilePath $exe -WorkingDirectory $Target
}
finally {
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
