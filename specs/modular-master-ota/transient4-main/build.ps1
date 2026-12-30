param([switch]$TlsProbe,[string]$RuntimeLab,[string]$Bootloader,[switch]$LabNoZigbee,[switch]$SizeZigbeeLab)
$ErrorActionPreference='Stop'
$root=(Get-Location).Path
$env:TEMP="$root/.m/tmp"; $env:TMP=$env:TEMP
$env:CARGO_BUILD_JOBS='1'; $env:CMAKE_BUILD_PARALLEL_LEVEL='1'
$env:IDF_COMPONENT_MANAGER='0'; $env:PYTHONUTF8='1'; $env:ESP_IDF_PATH_ISSUES='warn'; $env:MCU='esp32c6'
$env:IDF_PATH="$root/.embuild/espressif/esp-idf/v5.3.3"
$env:ESP_ROM_ELF_DIR="$root/.embuild/espressif/tools/esp-rom-elfs/20240305"
$env:PATH="$root/.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts;$env:PATH"
$env:CRAB_TRANSIENT4_LAB_NO_ZIGBEE=if($LabNoZigbee){'1'}else{'0'}
$env:CRAB_TRANSIENT4_ZIGBEE_SIZE=if($SizeZigbeeLab){'1'}else{'0'}
if($SizeZigbeeLab -and (!$RuntimeLab -or $LabNoZigbee)){throw 'SizeZigbeeLab requires explicit RuntimeLab with Zigbee'}
if($RuntimeLab){
  if($TlsProbe -or !$Bootloader){throw 'runtime lab needs explicit fixture dir and bootloader'}
  & node specs/modular-master-ota/transient4-main/stage.mjs runtime $RuntimeLab $Bootloader
}else{if($TlsProbe){& node specs/modular-master-ota/transient4-main/stage.mjs tls}else{& node specs/modular-master-ota/transient4-main/stage.mjs}}
if($LASTEXITCODE -ne 0){throw 'stage failed'}
$stage="$root/.m/t4m";$target="$root/.m/t4b"
$features='zigbee-rs,transient4-control'
if($LabNoZigbee){
  if(!$RuntimeLab -or (!(Test-Path -LiteralPath (Join-Path $RuntimeLab 'next-lab')) -and !(Test-Path -LiteralPath (Join-Path $RuntimeLab 'restore-lab')))){throw 'No-Zigbee is only for explicit synthetic next/restore runtime lab'}
  $features='transient4-control'
}
if($RuntimeLab){$features+=',transient4-runtime-test'; if(Test-Path -LiteralPath (Join-Path $RuntimeLab 'live-route-lab')) { if(!(Test-Path -LiteralPath (Join-Path $RuntimeLab 'compact-plan-lab'))){throw 'live route requires compact signed offer'}; $features+=',transient4-live-route' }; if(Test-Path -LiteralPath (Join-Path $RuntimeLab 'old-main-cut-lab')) { if(!(Test-Path -LiteralPath (Join-Path $RuntimeLab 'handoff-lab')) -or (Test-Path -LiteralPath (Join-Path $RuntimeLab 'restore-lab'))){throw 'old main cut only in explicit handoff lab'}; $features+=',transient4-old-main-cut' }; if(Test-Path -LiteralPath (Join-Path $RuntimeLab 'compact-plan-lab')) { $features+=',transient4-compact-plan' }; if(Test-Path -LiteralPath (Join-Path $RuntimeLab 'reconcile-cut-lab')) { if(!(Test-Path -LiteralPath (Join-Path $RuntimeLab 'restore-lab'))){throw 'cut only in explicit restore lab'}; $features+=',transient4-reconcile-cut' }}
if($RuntimeLab -and (Test-Path -LiteralPath (Join-Path $RuntimeLab 'production-provider-lab'))){$features+=',transient4-production-runtime-test'}
Push-Location "$stage/firmware/master-rs"
try {
  & cargo +nightly-2026-09-20 build --locked --offline --release --target riscv32imac-esp-espidf --features $features --target-dir $target -j 1
  if($LASTEXITCODE -ne 0){throw 'offline build failed'}
} finally { Pop-Location }
$elf="$target/riscv32imac-esp-espidf/release/crab-master-rs"
$imageName='master.bin'
if($RuntimeLab){$imageName='master-runtime-lab.bin'}
& espflash save-image --skip-update-check --chip esp32c6 --flash-mode dio --flash-freq 80mhz --flash-size 4mb $elf "$target/$imageName"
if($LASTEXITCODE -ne 0){throw 'image conversion failed'}
$image=Get-Item "$target/$imageName"
$image | Format-List FullName,Length
Get-FileHash $image.FullName -Algorithm SHA256 | Format-List
if($image.Length -gt 0x260000){throw 'probe image exceeds slot'}
$dir="$target/riscv32imac-esp-espidf/release/build/esp-idf-sys"
$configs=@(Get-ChildItem $dir -Recurse -Filter sdkconfig -File | Where-Object {$_.Directory.Name -eq 'out'})
if($configs.Count -lt 1){throw 'Missing sdkconfig'}
# Package-profile overrides can yield two isolated SDK build hashes.
# Verify every complete candidate, never silently select an old table.
foreach($cfgFile in $configs){
$config=Get-Content $cfgFile.FullName -Raw
foreach($flag in @('CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y','CONFIG_ESPTOOLPY_FLASHMODE_DIO=y','CONFIG_ESPTOOLPY_FLASHSIZE_4MB=y','CONFIG_PARTITION_TABLE_CUSTOM=y','CONFIG_PARTITION_TABLE_MD5=y','# CONFIG_BOOTLOADER_SKIP_VALIDATE_ALWAYS is not set','# CONFIG_BOOTLOADER_SKIP_VALIDATE_ON_POWER_ON is not set','# CONFIG_BOOTLOADER_SKIP_VALIDATE_IN_DEEP_SLEEP is not set','# CONFIG_SECURE_FLASH_ENC_ENABLED is not set')){
  if(!$config.Contains($flag)){throw "Missing sdkconfig: $flag"}
}
if($config.Contains('CONFIG_ESPTOOLPY_FLASHMODE_QIO=y')){throw 'Mixed QIO/DIO runtime prohibited'}
if($TlsProbe -or $RuntimeLab){foreach($flag in @('# CONFIG_MBEDTLS_CERTIFICATE_BUNDLE is not set','CONFIG_MBEDTLS_HAVE_TIME_DATE=y')){if(!$config.Contains($flag)){throw "Missing TLS sdkconfig: $flag"}}}
}
$tables=@(Get-ChildItem $dir -Recurse -Filter partition-table.bin -File)
if($tables.Count -lt 1){throw 'Missing partition table'}
foreach($table in $tables){
$tableHash=(Get-FileHash $table.FullName -Algorithm SHA256).Hash
if($tableHash -ne '4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c'){throw 'Actual SDK partition table differs'}
"partition table SHA256: $tableHash"
}
$nm="$root/.embuild/espressif/tools/riscv32-esp-elf/esp-13.2.0_20240530/riscv32-esp-elf/bin/riscv32-esp-elf-nm.exe"
$symbols=& $nm -C --defined-only $elf
if($LASTEXITCODE -ne 0){throw 'ELF nm failed'}
if($RuntimeLab){
 $required=@('local_completion.*verify_local','esp_partition_mmap','esp_partition_munmap','nvs_set_blob','nvs_commit'); if(Test-Path -LiteralPath (Join-Path $RuntimeLab 'production-provider-lab')) { $required+=@('ota_boot.*Parts.*discover','ota_boot.*write_local','ota_boot.*run_production_test','ota_boot.*dispatch_pending','ota_boot.*live.*worker','ota_boot.*live.*prepare_backup','live_control.*commit_prepared','ota_boot.*live.*handoff_to_recovery','ota_boot.*pending_restore.*restore_new_main','ota_boot.*pending_restore.*resume_old_main','ota_boot.*live.*continue_handoff','ota_boot.*pending_link.*PendingLink.*start','zigbee_core.*zdo') } elseif(Test-Path -LiteralPath (Join-Path $RuntimeLab 'provisioned-runtime-lab')) { $required+=@('ota_boot.*Parts.*discover','ota_boot.*write_local','board.*run_verified_usb_test','board.*netcmd.*start','BootContext.*negotiate','ota_boot.*live.*prepare_backup','live_control.*commit_prepared','ota_boot.*live.*handoff_to_recovery','ota_boot.*pending_restore.*restore_new_main','ota_boot.*pending_link.*PendingLink.*start') } elseif(Test-Path -LiteralPath (Join-Path $RuntimeLab 'normal-runtime-lab')) { $required+=@('transient_probe.*runtime_lab','board.*run_runtime','board.*netcmd.*start') }else{$required+=@('transient_probe.*runtime_lab','board.*probe_storage_runtime')}; foreach($s in $required){
   if(!($symbols|Select-String -Pattern $s)){throw "Runtime lab missing symbol $s"}
 }
}else{
foreach($s in @('transient_probe.*storage_probe','transient_probe.*runtime_probe','transient_probe.*local_install_probe','transient_probe.*local_boot_probe','local_completion.*verify_local','board.*probe_storage_boot','transient_probe.*journal_probe','transient_probe.*header_probe','transient_probe.*mirror_cas','lease_receipt.*verify_fresh','lease_receipt.*verify_completed_offline','lease_receipt.*open_lease','TRANSIENT4_LINK_GATE','esp_partition_read','esp_partition_write','esp_partition_erase_range','esp_partition_mmap','esp_partition_munmap','nvs_open_from_partition','nvs_set_blob','nvs_commit')){
  if(!($symbols | Select-String -Pattern $s)){throw "Missing ELF symbol: $s"}
}
$symbols | Select-String -Pattern 'transient_probe.*(storage_probe|journal_probe|header_probe|mirror_cas)|TRANSIENT4_LINK_GATE'
if($TlsProbe){foreach($s in @('transient_tls_probe.*upload','transient_tls_probe.*verify_download','transient_tls_probe.*restore','esp_tls_conn_new_sync','mbedtls_ssl_close_notify','mbedtls_ssl_read','mbedtls_ssl_write','mbedtls_ssl_handshake')){if(!($symbols|Select-String -Pattern $s)){throw "TLS probe missing symbol $s"}}}
}


$python="$root/.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts/python.exe"
& $python -m esptool --chip esp32c6 image_info "$target/$imageName"
if($LASTEXITCODE -ne 0){throw 'App image info failed'}
