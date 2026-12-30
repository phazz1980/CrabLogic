param([ValidateSet('ota8','ota16')][string]$Layout)
$ErrorActionPreference = 'Stop'
$root = (Get-Location).Path
$python = "$root/.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts/python.exe"
$idf = "$root/.embuild/espressif/esp-idf/v5.3.3"
$target = "$root/.m/mgmt-build-$Layout/riscv32imc-esp-espidf/release/build"
$out = @(Get-ChildItem "$target/esp-idf-sys" -Directory | ForEach-Object { Join-Path $_.FullName 'out/build' } | Where-Object { Test-Path $_ })
if ($out.Count -ne 1) { throw 'Unexpected ESP-IDF output count' }
$table = "$($out[0])/partition_table/partition-table.bin"
$boot = "$($out[0])/bootloader/bootloader.bin"
$reference = "$root/.m/verified-$Layout-partitions.bin"
& $python "$idf/components/partition_table/gen_esp32part.py" "$root/specs/modular-master-ota/layouts/$Layout.csv" $reference
if ($LASTEXITCODE -ne 0) { throw 'Partition generation failed' }
$actualMd5 = (Get-FileHash $table -Algorithm MD5).Hash
if ($actualMd5 -ne (Get-FileHash $reference -Algorithm MD5).Hash) { throw 'Partition table mismatch' }
Write-Output "Partition table MD5 $actualMd5"
foreach ($image in @("$root/.m/mgmt-build-$Layout/master.bin", $boot)) {
    & $python -m esptool --chip esp32c3 image_info $image
    if ($LASTEXITCODE -ne 0) { throw 'Image verification failed' }
}
$cfg = Get-Content "$($out[0])/../sdkconfig" -Raw
$bootCfg = Get-Content "$($out[0])/bootloader/config/sdkconfig.h" -Raw
if (!$bootCfg.Contains('#define CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE 1')) { throw 'Bootloader rollback missing' }
foreach ($flag in @('CONFIG_MBEDTLS_TLS_SERVER_AND_CLIENT=y','CONFIG_MBEDTLS_SSL_KEEP_PEER_CERTIFICATE=y','CONFIG_MBEDTLS_HAVE_TIME_DATE=y','CONFIG_MQTT_TRANSPORT_SSL=y')) {
    if (!$cfg.Contains($flag)) { throw "Missing sdkconfig $flag" }
}
Write-Output 'TLS, MQTT and bootloader rollback settings verified'
