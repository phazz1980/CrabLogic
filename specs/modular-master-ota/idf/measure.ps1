param([ValidateSet("ota8","ota16")][string]$Layout="ota8")
$ErrorActionPreference="Stop"
$root=(Get-Location).Path
& node specs/modular-master-ota/idf/stage.mjs $Layout
if ($LASTEXITCODE -ne 0) { throw "Stage failed" }
$env:TEMP="$root/.m/tmp"; $env:TMP=$env:TEMP
$env:CARGO_BUILD_JOBS="1"; $env:CMAKE_BUILD_PARALLEL_LEVEL="1"
$env:PYTHONUTF8="1"; $env:ESP_IDF_PATH_ISSUES="warn"; $env:MCU="esp32c3"
$env:IDF_PATH="$root/.embuild/espressif/esp-idf/v5.3.3"
$env:ESP_ROM_ELF_DIR="$root/.embuild/espressif/tools/esp-rom-elfs/20240305"
$env:PATH="$root/.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts;$env:PATH"
$stage=if($Layout -eq "ota8"){"$root/.m/otap"}else{"$root/.m/otap16"}
$target=if($Layout -eq "ota8"){"$root/.m/otao"}else{"$root/.m/otax"}
$mb=if($Layout -eq "ota8"){"8"}else{"16"}
$main="$stage/firmware/master-rs/src/main.rs"
if ((Get-Item $main).LinkType -or (Get-Item (Split-Path $main)).LinkType) { throw "Unexpected link" }
$original=[IO.File]::ReadAllText($main)
$needle="core_flash::link_probe();"
if (($original.Split($needle).Length) -ne 2) { throw "Unexpected probe" }
Push-Location "$stage/firmware/master-rs"
try {
    & cargo build --offline --locked --release --target riscv32imc-esp-espidf --target-dir $target -j 1
    if ($LASTEXITCODE -ne 0) { throw "Full build failed" }
    $elf="$target/riscv32imc-esp-espidf/release/crab-master-rs"
    & espflash save-image --skip-update-check --chip esp32c3 --flash-mode qio --flash-freq 80mhz --flash-size "${mb}mb" $elf "$target/full.bin"
    if ($LASTEXITCODE -ne 0) { throw "Full image failed" }
    try {
        [IO.File]::WriteAllText($main,$original.Replace($needle,"// Link probe disabled for size measurement."))
        & cargo build --offline --locked --release --target riscv32imc-esp-espidf --target-dir $target -j 1
        if ($LASTEXITCODE -ne 0) { throw "Baseline build failed" }
        & espflash save-image --skip-update-check --chip esp32c3 --flash-mode qio --flash-freq 80mhz --flash-size "${mb}mb" $elf "$target/unlinked.bin"
        if ($LASTEXITCODE -ne 0) { throw "Baseline image failed" }
    } finally { [IO.File]::WriteAllText($main,$original) }
    & cargo build --offline --locked --release --target riscv32imc-esp-espidf --target-dir $target -j 1
    if ($LASTEXITCODE -ne 0) { throw "Restore build failed" }
    & espflash save-image --skip-update-check --chip esp32c3 --flash-mode qio --flash-freq 80mhz --flash-size "${mb}mb" $elf "$target/master.bin"
    if ($LASTEXITCODE -ne 0) { throw "Restored image failed" }
    if ((Get-FileHash "$target/master.bin").Hash -ne (Get-FileHash "$target/full.bin").Hash) {
        throw "Restored image differs from full image"
    }
    Get-Item "$target/full.bin","$target/unlinked.bin" | Select-Object Name,Length
} finally { Pop-Location }
