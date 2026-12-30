param([ValidateSet("ota8","ota16")][string]$Layout = "ota8")
$ErrorActionPreference = "Stop"
$root = (Get-Location).Path
& node specs/modular-master-ota/idf/stage.mjs $Layout
if ($LASTEXITCODE -ne 0) { throw "Stage generation failed" }
$env:TEMP = "$root/.m/tmp"
$env:TMP = $env:TEMP
$env:CARGO_BUILD_JOBS = "1"
$env:CMAKE_BUILD_PARALLEL_LEVEL = "1"
$env:PYTHONUTF8 = "1"
$env:ESP_IDF_PATH_ISSUES = "warn"
$env:MCU = "esp32c3"
$env:IDF_PATH = "$root/.embuild/espressif/esp-idf/v5.3.3"
$env:ESP_ROM_ELF_DIR = "$root/.embuild/espressif/tools/esp-rom-elfs/20240305"
$env:PATH = "$root/.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts;$env:PATH"
$target = if ($Layout -eq "ota8") { "$root/.m/otao" } else { "$root/.m/otax" }
$stage = if ($Layout -eq "ota8") { "$root/.m/otap" } else { "$root/.m/otap16" }
Push-Location "$stage/firmware/master-rs"
try {
    & cargo build --offline --locked --release --target riscv32imc-esp-espidf --target-dir $target -j 1
    if ($LASTEXITCODE -ne 0) { throw "Cargo build failed" }
} finally { Pop-Location }
& node specs/modular-master-ota/idf/verify.mjs $Layout --app
if ($LASTEXITCODE -ne 0) { throw "Application partition verification failed" }
$mb = if ($Layout -eq "ota8") { "8" } else { "16" }
$configs = @(Get-ChildItem "$target/riscv32imc-esp-espidf/release/build/esp-idf-sys" -Directory |
    ForEach-Object { Join-Path $_.FullName "out/sdkconfig" } | Where-Object { Test-Path $_ })
if ($configs.Count -ne 1) { throw "Expected one ESP-IDF sdkconfig" }
$config = Get-Content $configs[0] -Raw
if ($config -notmatch 'CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y' -or
    $config -notmatch "CONFIG_ESPTOOLPY_FLASHSIZE_${mb}MB=y" -or
    !$config.Contains("layouts/$Layout.csv")) { throw "Unexpected ESP-IDF configuration" }
$elf = "$target/riscv32imc-esp-espidf/release/crab-master-rs"
& espflash save-image --skip-update-check --chip esp32c3 --flash-mode qio --flash-freq 80mhz --flash-size "${mb}mb" $elf "$target/master.bin"
if ($LASTEXITCODE -ne 0) { throw "Image conversion failed" }
Get-Item "$target/master.bin" | Select-Object FullName,Length
