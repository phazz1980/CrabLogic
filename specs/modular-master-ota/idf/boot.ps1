param([ValidateSet("ota8","ota16")][string]$Layout = "ota8")
$ErrorActionPreference = "Stop"
$root = (Get-Location).Path
if (!(Test-Path "$root/specs/modular-master-ota/idf/CMakeLists.txt")) { throw "Run from repository root" }
$stage = "$root/.m/otab-$Layout"
if (!(Test-Path $stage)) {
    New-Item -ItemType Directory -Force "$stage/main" | Out-Null
    "CrabLogic OTA boot probe" | Set-Content -Encoding utf8 "$stage/.crab-ota-boot"
    Copy-Item "$root/specs/modular-master-ota/idf/CMakeLists.txt" "$stage/CMakeLists.txt"
    'idf_component_register(SRCS "main.c")' | Set-Content -Encoding utf8 "$stage/main/CMakeLists.txt"
    'void app_main(void) {}' | Set-Content -Encoding utf8 "$stage/main/main.c"
}
if (!(Test-Path "$stage/.crab-ota-boot") -or !(Test-Path "$stage/main/main.c")) { throw "Unexpected staging directory" }
foreach ($p in @($stage, "$stage/main", "$stage/sdkconfig.defaults", "$stage/build")) {
    if ((Test-Path -LiteralPath $p) -and (Get-Item -Force -LiteralPath $p).LinkType) { throw "Unexpected staging link" }
}
$csv = "$root/specs/modular-master-ota/layouts/$Layout.csv".Replace("\", "/")
$mb = if ($Layout -eq "ota8") { "8" } else { "16" }
$defaults = (Get-Content "$root/firmware/master-rs/sdkconfig.defaults" -Raw).Replace("CONFIG_ESPTOOLPY_FLASHSIZE_4MB=y", "CONFIG_ESPTOOLPY_FLASHSIZE_${mb}MB=y")
$defaults += "`nCONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y`nCONFIG_PARTITION_TABLE_CUSTOM=y`nCONFIG_PARTITION_TABLE_CUSTOM_FILENAME=`"$csv`"`n"
$defaults | Set-Content -Encoding utf8 "$stage/sdkconfig.defaults"
$env:TEMP = "$root/.m/tmp"
$env:TMP = $env:TEMP
$env:PYTHONUTF8 = "1"
$env:IDF_PATH = "$root/.embuild/espressif/esp-idf/v5.3.3"
$env:IDF_TOOLS_PATH = "$root/.embuild/espressif"
$env:IDF_COMPONENT_MANAGER = "0"
$env:ESP_ROM_ELF_DIR = "$root/.embuild/espressif/tools/esp-rom-elfs/20240305"
$env:CMAKE_BUILD_PARALLEL_LEVEL = "1"
$env:PATH = "$root/.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts;$root/.embuild/espressif/tools/cmake/3.30.2/bin;$root/.embuild/espressif/tools/ninja/1.12.1;$root/.embuild/espressif/tools/riscv32-esp-elf/esp-13.2.0_20240530/riscv32-esp-elf/bin;$env:PATH"
$python = "$root/.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts/python.exe"
& $python "$env:IDF_PATH/tools/idf.py" -C $stage -B "$stage/build" -D IDF_TARGET=esp32c3 reconfigure
if ($LASTEXITCODE -ne 0) { throw "ESP-IDF configure failed" }
& ninja -C "$stage/build" -j 1 bootloader partition-table
if ($LASTEXITCODE -ne 0) { throw "ESP-IDF build failed" }
$config = Get-Content "$stage/sdkconfig" -Raw
if ($config -notmatch 'CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y' -or
    $config -notmatch "CONFIG_ESPTOOLPY_FLASHSIZE_${mb}MB=y" -or
    !$config.Contains("layouts/$Layout.csv")) { throw "Invalid SDK configuration" }
& node specs/modular-master-ota/idf/verify.mjs $Layout
if ($LASTEXITCODE -ne 0) { throw "Boot partition verification failed" }
