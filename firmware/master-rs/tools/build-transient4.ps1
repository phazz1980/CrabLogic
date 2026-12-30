# C6 managed candidate, separate SDK configuration and target from release.
param([ValidatePattern('^[a-zA-Z0-9_]+$')][string]$LabVariant)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../..')).Path
$esp = Join-Path $root '.embuild/espressif'
$target = Join-Path $root '.m/wf'
$temp = Join-Path $root '.m/tmp4'
$master = Join-Path $root 'firmware/master-rs'
New-Item -ItemType Directory -Force $temp, $target | Out-Null
$env:TEMP = $temp
$env:TMP = $temp
$env:CARGO_BUILD_JOBS = '1'
$env:CMAKE_BUILD_PARALLEL_LEVEL = '1'
$env:MCU = 'esp32c6'
$env:ESP_IDF_PATH_ISSUES = 'warn'
$env:PYTHONUTF8 = '1'
$env:PATH = "$esp/python_env/idf5.3_py3.11_env/Scripts;$env:PATH"
$env:LIBCLANG_PATH = "$esp/tools/esp-clang/16.0.1-fe4f10a809/esp-clang/bin"

# Never inherit the normal single-app/QIO configuration for managed OTA.
$csv = (Join-Path $root 'specs/modular-master-ota/transient4-layout/partitions.esp32c6.csv').Replace('\','/')
$defaults = Join-Path $target 'sdkconfig.managed.defaults'
$base = [IO.File]::ReadAllText((Join-Path $master 'sdkconfig.defaults'))
if (!$base.Contains('CONFIG_ESPTOOLPY_FLASHMODE_QIO=y')) { throw 'Unexpected base flash mode' }
$base = $base.Replace('CONFIG_ESPTOOLPY_FLASHMODE_QIO=y','CONFIG_ESPTOOLPY_FLASHMODE_DIO=y')
$base += [Environment]::NewLine + (@(
    'CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y',
    'CONFIG_PARTITION_TABLE_CUSTOM=y',
    ('CONFIG_PARTITION_TABLE_CUSTOM_FILENAME="' + $csv + '"'),
    'CONFIG_BOOTLOADER_SKIP_VALIDATE_ALWAYS=n',
    'CONFIG_BOOTLOADER_SKIP_VALIDATE_ON_POWER_ON=n',
    'CONFIG_BOOTLOADER_SKIP_VALIDATE_IN_DEEP_SLEEP=n',
    'CONFIG_MBEDTLS_CERTIFICATE_BUNDLE=n',
    'CONFIG_MBEDTLS_HAVE_TIME_DATE=y'
) -join [Environment]::NewLine) + [Environment]::NewLine
[IO.File]::WriteAllText($defaults,$base)
Copy-Item -LiteralPath (Join-Path $master 'sdkconfig.defaults.esp32c6.zigbee_rs') -Destination "$defaults.esp32c6" -Force
$env:ESP_IDF_SDKCONFIG_DEFAULTS = $defaults
$env:ESP_IDF_SDKCONFIG = Join-Path $target 'no-local-sdkconfig'
$extra = @()
if ($LabVariant) { $extra = @('-C',"metadata=$LabVariant") }
Push-Location $master
try {
    cargo rustc --bin crab-master-rs --locked --offline --release --target riscv32imac-esp-espidf --features 'zigbee-rs,transient4-control' --target-dir $target -j 1 -- -C opt-level=s @extra
    if ($LASTEXITCODE -ne 0) { throw 'C6 build failed' }
    $sdk = Join-Path $target 'riscv32imac-esp-espidf/release/build/esp-idf-sys'
    $configs = @(Get-ChildItem $sdk -Recurse -Filter sdkconfig -File | Where-Object {$_.Directory.Name -eq 'out'})
    if ($configs.Count -eq 0) { throw 'Missing generated SDK configuration' }
    foreach ($cfg in $configs) {
        $actual = [IO.File]::ReadAllText($cfg.FullName)
        foreach ($flag in @('CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y','CONFIG_ESPTOOLPY_FLASHMODE_DIO=y','CONFIG_ESPTOOLPY_FLASHSIZE_4MB=y','CONFIG_PARTITION_TABLE_CUSTOM=y','CONFIG_PARTITION_TABLE_MD5=y','# CONFIG_MBEDTLS_CERTIFICATE_BUNDLE is not set','CONFIG_MBEDTLS_HAVE_TIME_DATE=y','# CONFIG_BOOTLOADER_SKIP_VALIDATE_ALWAYS is not set','# CONFIG_BOOTLOADER_SKIP_VALIDATE_ON_POWER_ON is not set','# CONFIG_BOOTLOADER_SKIP_VALIDATE_IN_DEEP_SLEEP is not set')) {
            if (!$actual.Contains($flag)) { throw "Wrong managed SDK flag in $($cfg.FullName): $flag" }
        }
        if (!$actual.Contains(('CONFIG_PARTITION_TABLE_FILENAME="' + $csv + '"')) -or $actual.Contains('CONFIG_ESPTOOLPY_FLASHMODE_QIO=y')) { throw 'Wrong managed layout or flash mode' }
    }
    $tables = @(Get-ChildItem $sdk -Recurse -Filter partition-table.bin -File)
    if ($tables.Count -eq 0) { throw 'Missing generated partition table' }
    foreach ($table in $tables) {
        if ((Get-FileHash $table.FullName -Algorithm SHA256).Hash -ne '4E8B0392660DE795ECBD6ADD2BDCB8A071319D60B19D308E7D7B50FEF229BF7C') { throw 'Generated partition table does not match transient4' }
    }
    $elf = Join-Path $target 'riscv32imac-esp-espidf/release/crab-master-rs'
    $image = Join-Path $target 'main-size.bin'
    if ($LabVariant) { $image = Join-Path $target "main-$LabVariant.bin" }
    espflash save-image --skip-update-check --chip esp32c6 --flash-mode dio --flash-freq 80mhz --flash-size 4mb $elf $image
    if ($LASTEXITCODE -ne 0) { throw 'Image conversion failed' }
    $size = (Get-Item $image).Length
    if ($size -gt 0x260000) { throw "Main image exceeds the 0x260000 slot: $size" }
    Write-Output "Main $size bytes, spare $((0x260000) - $size), SHA256 $((Get-FileHash $image -Algorithm SHA256).Hash)"
} finally {
    Pop-Location
}
