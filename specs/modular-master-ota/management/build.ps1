param([ValidateSet('ota8','ota16')][string]$Layout='ota8')
$ErrorActionPreference='Stop'
$root=(Get-Location).Path
$env:TEMP="$root/.m/tmp"; $env:TMP=$env:TEMP
$env:CARGO_BUILD_JOBS='1'; $env:CMAKE_BUILD_PARALLEL_LEVEL='1'
$env:PYTHONUTF8='1'; $env:ESP_IDF_PATH_ISSUES='warn'; $env:MCU='esp32c3'
$env:IDF_PATH="$root/.embuild/espressif/esp-idf/v5.3.3"
$env:ESP_ROM_ELF_DIR="$root/.embuild/espressif/tools/esp-rom-elfs/20240305"
$env:PATH="$root/.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts;$env:PATH"
& node specs/modular-master-ota/management/stage.mjs $Layout
if ($LASTEXITCODE -ne 0) { throw 'Stage failed' }
$stage="$root/.m/mgmt-$Layout"; $target="$root/.m/mgmt-build-$Layout"
Push-Location "$stage/firmware/master-rs"
try {
    & cargo build --offline --locked --release --target riscv32imc-esp-espidf --target-dir $target -j 1
    if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }
} finally { Pop-Location }
$mb=if($Layout -eq 'ota8'){8}else{16}
$elf="$target/riscv32imc-esp-espidf/release/crab-master-rs"
& espflash save-image --skip-update-check --chip esp32c3 --flash-mode qio --flash-freq 80mhz --flash-size "${mb}mb" $elf "$target/master.bin"
if ($LASTEXITCODE -ne 0) { throw 'Image conversion failed' }
$configs=@(Get-ChildItem "$target/riscv32imc-esp-espidf/release/build/esp-idf-sys" -Directory | ForEach-Object { Join-Path $_.FullName 'out/sdkconfig' } | Where-Object { Test-Path $_ })
if ($configs.Count -ne 1) { throw 'Unexpected sdkconfig count' }
$config=Get-Content $configs[0] -Raw
foreach ($flag in @('CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y',"CONFIG_ESPTOOLPY_FLASHSIZE_${mb}MB=y",'CONFIG_MBEDTLS_TLS_SERVER_AND_CLIENT=y','CONFIG_MBEDTLS_SSL_KEEP_PEER_CERTIFICATE=y','CONFIG_MBEDTLS_HAVE_TIME_DATE=y','CONFIG_MQTT_TRANSPORT_SSL=y')) {
    if (!$config.Contains($flag)) { throw "Missing sdkconfig: $flag" }
}
$slot=if($Layout -eq 'ota8'){0x280000}else{0x300000}
$image=Get-Item "$target/master.bin"
if ($image.Length -gt $slot) { throw 'Image exceeds OTA slot' }
Get-Item $image | Select-Object FullName,Length
Get-FileHash $image.FullName -Algorithm SHA256
