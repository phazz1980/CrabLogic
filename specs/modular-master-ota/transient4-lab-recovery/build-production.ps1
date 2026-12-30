$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
$esp = Join-Path $root '.embuild/espressif'
$build = Join-Path $root '.m/wc'
$env:IDF_PATH = "$esp/esp-idf/v5.3.3"
$env:IDF_TOOLS_PATH = $esp
$env:IDF_PYTHON_ENV_PATH = "$esp/python_env/idf5.3_py3.11_env"
$env:ESP_ROM_ELF_DIR = "$esp/tools/esp-rom-elfs/20240305"
$env:TEMP = "$root/.m/tmp4"
$env:TMP = $env:TEMP
$env:PYTHONUTF8 = '1'
$env:CMAKE_BUILD_PARALLEL_LEVEL = '1'
$env:IDF_COMPONENT_MANAGER = '0'
$env:PATH = "$env:IDF_PYTHON_ENV_PATH/Scripts;$esp/tools/cmake/3.30.2/bin;$esp/tools/ninja/1.12.1;$esp/tools/riscv32-esp-elf/esp-13.2.0_20240530/riscv32-esp-elf/bin;$env:PATH"
New-Item -ItemType Directory -Force $build, $env:TEMP | Out-Null
Push-Location $PSScriptRoot
try {
    & "$env:IDF_PYTHON_ENV_PATH/Scripts/python.exe" "$env:IDF_PATH/tools/idf.py" -B $build `
        -D "SDKCONFIG=$build/sdkconfig" -D IDF_TARGET=esp32c6 -D TR4_MTLS_RECOVERY=1 -D TR4_PRODUCTION_RECOVERY=1 build
    if ($LASTEXITCODE -ne 0) { throw 'Recovery build failed' }
    $image = Join-Path $build 'crab_transient4_lab_recovery.bin'
    $size = (Get-Item $image).Length
    if ($size -gt 0xc0000) { throw "Recovery exceeds the 0xc0000 slot: $size" }
    Write-Output "Recovery $size bytes, spare $((0xc0000) - $size), SHA256 $((Get-FileHash $image -Algorithm SHA256).Hash)"
} finally {
    Pop-Location
}
