# Release build of CrabLogic and assembly of the distribution folder and archive.
# Usage: build.cmd (double-click) or `powershell -File scripts\build-dist.ps1 [-NoZip] [-Release]`. `-Release` (for a published release) leaves out the build-time mark.
# -Release includes -BuildMaster and uses a fresh staging directory for all four chips;
# without it the last built master images are copied into firmware\<chip>\.
param([switch]$NoZip, [switch]$Release, [switch]$BuildMaster)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist\CrabLogic'
if ($Release) {
    $BuildMaster = $true
    $dist = Join-Path $root ("dist\stage-" + [guid]::NewGuid().ToString("N") + "\CrabLogic")
}
$zip = Join-Path $root 'dist\CrabLogic.zip'
$bins = 'crablogic-editor.exe', 'crablogic-mcp.exe', 'crablogic-web.exe', 'crablogic.exe', 'crablogic-pdf.exe'

# The editor running from dist is closed before the build and started again afterwards.
$script:reopen = $false

function Start-Editor {
    if (-not $script:reopen) { return }
    $script:reopen = $false
    Write-Host 'Запускаю редактор снова.' -ForegroundColor Cyan
    Start-Process (Join-Path $dist 'crablogic-editor.exe')
}

function Fail($msg) {
    Write-Host "ОШИБКА: $msg" -ForegroundColor Red
    Start-Editor
    exit 1
}

function Get-DistProcesses($names) {
    Get-Process -Name $names -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and $_.Path.StartsWith($dist, [StringComparison]::OrdinalIgnoreCase) }
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Fail 'cargo не найден. Установите Rust: https://rustup.rs (toolchain MSVC).'
}

# Close the editor politely: with unsaved changes it asks to save, so wait for the answer.
$editors = @(Get-DistProcesses 'crablogic-editor')
if ($editors.Count -gt 0) {
    Write-Host 'Закрываю редактор (если есть несохранённые изменения — ответьте в его окне)...' -ForegroundColor Yellow
    $script:reopen = $true
    $editors | ForEach-Object { [void]$_.CloseMainWindow() }
    $deadline = [DateTime]::Now.AddMinutes(3)
    while ((Get-DistProcesses 'crablogic-editor') -and [DateTime]::Now -lt $deadline) {
        Start-Sleep -Milliseconds 300
    }
    if (Get-DistProcesses 'crablogic-editor') { Fail 'редактор не закрылся за 3 минуты — сборка отменена.' }
}

# A running exe (e.g. crablogic-mcp started by Claude) cannot be overwritten but can be renamed:
# move locked binaries aside so cargo can write new ones; remove leftovers when free.
$releaseDir = Join-Path $root 'target\release'
Get-ChildItem $releaseDir -Filter '*.exe.old*' -ErrorAction SilentlyContinue |
    ForEach-Object { try { Remove-Item $_.FullName -Force -ErrorAction Stop } catch {} }
Get-ChildItem (Join-Path $releaseDir 'deps') -Filter '*.exe.old*' -ErrorAction SilentlyContinue |
    ForEach-Object { try { Remove-Item $_.FullName -Force -ErrorAction Stop } catch {} }
# cargo keeps a hard link of each exe in deps\ (with `_` for `-`): a running exe locks both.
$locked = $bins + ($bins | ForEach-Object { Join-Path 'deps' ($_ -replace '-', '_') })
foreach ($bin in $locked) {
    $path = Join-Path $releaseDir $bin
    if (-not (Test-Path $path)) { continue }
    try {
        [System.IO.File]::Open($path, 'Open', 'ReadWrite', 'None').Close()
    } catch {
        $old = "$path.old-$([DateTime]::Now.Ticks)"
        Move-Item $path $old -Force
        Write-Host "$bin запущен — старая копия отодвинута в $(Split-Path -Leaf $old)" -ForegroundColor Yellow
    }
}

Write-Host '== Сборка (cargo build --release) ==' -ForegroundColor Cyan
Push-Location $root
try {
    # A published release carries no build-time mark (see crab-editor/build.rs); local builds do.
    if ($Release) { $env:CRAB_RELEASE = '1' } else { Remove-Item Env:CRAB_RELEASE -ErrorAction SilentlyContinue }
    & cargo build --release --workspace --features crab-tauri/custom-protocol
    if ($LASTEXITCODE -ne 0) { Fail 'сборка не удалась, см. вывод cargo выше.' }
} finally {
    Pop-Location
}

$running = Get-DistProcesses ($bins | ForEach-Object { $_ -replace '\.exe$' })
if ($running) {
    # Helpers (crablogic-mcp, crablogic-web, crablogic) hold no user data: stop them so the files can be replaced.
    Write-Host "Останавливаю запущенные из dist: $(($running.Name | Sort-Object -Unique) -join ', ')" -ForegroundColor Yellow
    $running | Stop-Process -Force -ErrorAction SilentlyContinue
    $deadline = [DateTime]::Now.AddSeconds(10)
    while ((Get-DistProcesses ($bins | ForEach-Object { $_ -replace '\.exe$' })) -and [DateTime]::Now -lt $deadline) {
        Start-Sleep -Milliseconds 200
    }
    $left = @(Get-DistProcesses ($bins | ForEach-Object { $_ -replace '\.exe$' }))
    if ($left.Count -gt 0) {
        Fail "не удалось остановить: $(($left.Name | Sort-Object -Unique) -join ', ')."
    }
}

Write-Host '== Сборка папки dist\CrabLogic ==' -ForegroundColor Cyan
New-Item -ItemType Directory -Force $dist | Out-Null
foreach ($bin in $bins) {
    Copy-Item (Join-Path $root "target\release\$bin") $dist -Force
}

# Folders are mirrored; user_library in dist is left alone: it holds the user's own blocks.
# Leftovers of the C++ sketch build from earlier versions (`libs`, the ESP32 core, the CLI) are dropped from dist.
foreach ($old in 'Flprog_Network', 'libs', 'esp32core', 'arduino-cli.exe') {
    $oldPath = Join-Path $dist $old
    if (Test-Path $oldPath) { Remove-Item $oldPath -Recurse -Force }
}
foreach ($dir in 'library', 'examples') {
    $src = Join-Path $root $dir
    $dst = Join-Path $dist $dir
    if (-not (Test-Path $src)) {
        Write-Host "Пропуск: нет папки $dir" -ForegroundColor Yellow
        continue
    }
    # .crab (and .flp, its name before the rename) holds per-project caches (AOT images, board memo): not for distribution.
    & robocopy $src $dst /MIR /XD .crab .flp /NFL /NDL /NJH /NJS /NP | Out-Null
    # robocopy: codes below 8 mean success.
    if ($LASTEXITCODE -ge 8) { Fail "не удалось скопировать $dir (robocopy $LASTEXITCODE)." }
    # Excluded dirs are also kept from purging, so drop ones left from earlier copies.
    foreach ($cache in '.crab', '.flp') {
        Get-ChildItem $dst -Recurse -Directory -Force -Filter $cache | Remove-Item -Recurse -Force
    }
}
Copy-Item (Join-Path $PSScriptRoot 'dist-README.txt') (Join-Path $dist 'README.txt') -Force
# Start with a console (--console), for a window that does not open (video card, WebView2).
Copy-Item (Join-Path $PSScriptRoot 'run-console.cmd') (Join-Path $dist 'run-console.cmd') -Force
# AI instructions (skills, AGENTS.md/CLAUDE.md, Claude Code hooks, Cursor rules) and blocks_src\.
& (Join-Path $PSScriptRoot 'copy-skills.ps1') -Dest $dist

# Rust master images (crab-build/src/flash.rs): firmware\<chip>\ with the ELF, the partition table
# and info.toml (version, MODCAPS).
$masterTarget = if ($env:CRAB_MASTER_TARGET_DIR) {
    [IO.Path]::GetFullPath($env:CRAB_MASTER_TARGET_DIR)
} else { Join-Path $root '.m' }
$masterDir = Join-Path $root 'firmware\master-rs'
$masters = @(
    @{ chip = 'esp32'; target = 'xtensa-esp32-espidf'; arch = 'xtensa-esp32' },
    @{ chip = 'esp32c3'; target = 'riscv32imc-esp-espidf'; arch = 'rv32imc' },
    @{ chip = 'esp32s3'; target = 'xtensa-esp32s3-espidf'; arch = 'xtensa-esp32s3' },
    @{ chip = 'esp32c6'; target = 'riscv32imac-esp-espidf'; arch = 'esp32c6' }
)
if ($BuildMaster) {
    Write-Host '== Сборка Rust-мастера ==' -ForegroundColor Cyan
    $previousLibclang = $env:LIBCLANG_PATH
    $previousPythonUtf8 = $env:PYTHONUTF8
    $previousTools = $env:ESP_IDF_TOOLS_INSTALL_DIR
    if ($masterDir -match '[^\x00-\x7f]' -and $env:CRAB_MASTER_TARGET_DIR) {
        # Keep component paths free of spaces and characters outside the Windows code page.
        $stageRoot = Join-Path $masterTarget ("src-" + [guid]::NewGuid().ToString("N").Substring(0,8))
        $stageMaster = Join-Path $stageRoot 'firmware\master-rs'
        New-Item -ItemType Directory -Path $stageMaster -ErrorAction Stop | Out-Null
        Copy-Item -LiteralPath (Join-Path $root 'Cargo.toml') -Destination $stageRoot
        New-Item -ItemType Junction -Path (Join-Path $stageRoot 'crates') -Target (Join-Path $root 'crates') | Out-Null
        & robocopy $masterDir $stageMaster /E /XD target .git managed_components /R:1 /W:1 /NFL /NDL /NJH /NJS
        if ($LASTEXITCODE -ge 8) { Fail 'Не удалось подготовить исходники мастера.' }
        $masterDir = $stageMaster
        if (-not $previousTools) { $env:ESP_IDF_TOOLS_INSTALL_DIR = "custom:$masterTarget\tools" }
    }
    $env:PYTHONUTF8 = '1'
    Push-Location $masterDir
    try {
        & cargo build --release --target-dir $masterTarget
        if ($LASTEXITCODE -ne 0) { Fail 'мастер для ESP32-C3 не собран' }
        $rustupHome = (& rustup show home).Trim()
        $env:LIBCLANG_PATH = Join-Path $rustupHome 'toolchains\esp\xtensa-esp32-elf-clang\esp-clang\bin\libclang.dll'
        & cargo +esp build --release --target-dir $masterTarget --target xtensa-esp32-espidf
        if ($LASTEXITCODE -ne 0) { Fail 'мастер для ESP32 не собран' }
        & cargo +esp build --release --target-dir $masterTarget --target xtensa-esp32s3-espidf
        if ($LASTEXITCODE -ne 0) { Fail 'мастер для ESP32-S3 не собран' }
        $previousMcu = $env:MCU
        try {
            $env:MCU = 'esp32c6'
            & cargo +esp build --release --target-dir $masterTarget --target riscv32imac-esp-espidf --features zigbee-rs
            if ($LASTEXITCODE -ne 0) { Fail 'ESP32-C6 master build failed' }
        } finally {
            $env:MCU = $previousMcu
        }
    } finally {
        Pop-Location
        $env:LIBCLANG_PATH = $previousLibclang
        $env:PYTHONUTF8 = $previousPythonUtf8
        $env:ESP_IDF_TOOLS_INSTALL_DIR = $previousTools
    }
}
$version = (Select-String -Path (Join-Path $masterDir 'Cargo.toml') -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
$boardSrc = Get-Content (Join-Path $masterDir 'src\board\mod.rs') -Raw
foreach ($m in $masters) {
    $elf = Join-Path $masterTarget "$($m.target)\release\crab-master-rs"
    $out = Join-Path $dist "firmware\$($m.chip)"
    if (-not (Test-Path $elf)) {
        if ($BuildMaster) { Fail "Отсутствует обязательная прошивка $elf" }
        Write-Host "Пропуск: мастер для $($m.chip) не собран ($elf) — запустите с -BuildMaster." -ForegroundColor Yellow
        continue
    }
    New-Item -ItemType Directory -Force $out | Out-Null
    Copy-Item $elf (Join-Path $out 'crab-master-rs.elf') -Force
    $partitionName = if ($m.chip -eq 'esp32c6') { 'partitions.esp32c6.csv' } else { 'partitions.csv' }
    Copy-Item (Join-Path $masterDir $partitionName) (Join-Path $out 'partitions.csv') -Force
    $caps = [regex]::Match($boardSrc, 'const MODCAPS: &str = "([^"]*' + [regex]::Escape($m.arch) + ')"').Groups[1].Value
    if ($BuildMaster) {
        & node (Join-Path $PSScriptRoot 'check-master.cjs') (Join-Path $out 'crab-master-rs.elf') $m.chip $version $caps
        if ($LASTEXITCODE -ne 0) { Fail "ELF не соответствует исходникам для $($m.chip)" }
    }
    if ($m.chip -eq 'esp32c6' -and $BuildMaster) { $caps += ',aot' }
    "version = `"$version`"`nmodcaps = `"$caps`"`n" | Set-Content -Encoding utf8 (Join-Path $out 'info.toml')
    Write-Host "Мастер $($m.chip): $([math]::Round((Get-Item $elf).Length / 1MB, 1)) МБ (ELF)"
}

# Leftovers of the self-update of the editor that ran from this folder (`.update_backup` and
# `name (1)` copies) are not part of a distribution: the archive was 2x bigger with them. A
# folder that exists only as `name (1)` is renamed back first.
foreach ($copy in Get-ChildItem $dist -Force -Directory | Where-Object { $_.Name -match ' \(\d+\)$' }) {
    $orig = Join-Path $dist ($copy.Name -replace ' \(\d+\)$', '')
    if (-not (Test-Path $orig)) { Rename-Item $copy.FullName $orig; continue }
    Remove-Item $copy.FullName -Recurse -Force
}
$backup = Join-Path $dist '.update_backup'
if (Test-Path $backup) { Remove-Item $backup -Recurse -Force }

if (-not $NoZip) {
    Write-Host '== Архив dist\CrabLogic.zip ==' -ForegroundColor Cyan
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    # Build beside the existing archive; an interrupted build leaves the last good one intact.
    $stagedZip = "$zip.new"
    if (Test-Path -LiteralPath $stagedZip) {
        $stale = Get-Item -LiteralPath $stagedZip -Force
        if ($stale.PSIsContainer -or ($stale.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Unexpected staged archive path.'
        }
        Remove-Item -LiteralPath $stagedZip -Force
    }
    try {
        [System.IO.Compression.ZipFile]::CreateFromDirectory(
            $dist, $stagedZip, [System.IO.Compression.CompressionLevel]::Fastest, $true)
        if ($BuildMaster) {
            & (Join-Path $PSScriptRoot 'check-master-zip.ps1') -Archive $stagedZip -Stage $dist
        }
        if (Test-Path -LiteralPath $zip) {
            $previous = Get-Item -LiteralPath $zip -Force
            if ($previous.PSIsContainer -or ($previous.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw 'Unexpected final archive path.'
            }
            [IO.File]::Replace($stagedZip, $zip, [NullString]::Value)
        } else {
            [IO.File]::Move($stagedZip, $zip)
        }
    } finally {
        if (Test-Path -LiteralPath $stagedZip -PathType Leaf) {
            Remove-Item -LiteralPath $stagedZip -Force
        }
    }
}

Write-Host ''
Write-Host "Готово: $dist" -ForegroundColor Green
if (-not $NoZip) { Write-Host "Архив:  $zip" -ForegroundColor Green }
Start-Editor
