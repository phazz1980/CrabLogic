param(
  [Parameter(Mandatory)][string]$OutputDirectory,
  [Parameter(Mandatory)][string]$BuildRoot,
  [string]$EspRoot,
  [string]$Wamrc,
  [switch]$MqttTransport
)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
if(!$EspRoot){$EspRoot=Join-Path $root '.embuild/espressif'}
$esp=(Resolve-Path $EspRoot).Path
$out=[IO.Path]::GetFullPath($OutputDirectory)
$build=[IO.Path]::GetFullPath($BuildRoot)
if(Test-Path (Join-Path $out 'main.bin')){throw 'Managed output already exists'}
New-Item -ItemType Directory -Force $build,$out | Out-Null
$master=Join-Path $root 'firmware/master-rs'
$layout=Join-Path $root 'specs/modular-master-ota/transient4-layout'
$csv=(Join-Path $layout 'partitions.esp32c6.csv').Replace('\','/')
$cfg=Join-Path $build 'sdkconfig.managed.defaults'
$base=[IO.File]::ReadAllText((Join-Path $master 'sdkconfig.defaults')).Replace('CONFIG_ESPTOOLPY_FLASHMODE_QIO=y','CONFIG_ESPTOOLPY_FLASHMODE_DIO=y')
$base+="`nCONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y`nCONFIG_PARTITION_TABLE_CUSTOM=y`nCONFIG_PARTITION_TABLE_CUSTOM_FILENAME=`"$csv`"`nCONFIG_MBEDTLS_CERTIFICATE_BUNDLE=n`nCONFIG_MBEDTLS_HAVE_TIME_DATE=y`nCONFIG_BOOTLOADER_SKIP_VALIDATE_ALWAYS=n`nCONFIG_BOOTLOADER_SKIP_VALIDATE_ON_POWER_ON=n`nCONFIG_BOOTLOADER_SKIP_VALIDATE_IN_DEEP_SLEEP=n`n"
[IO.File]::WriteAllText($cfg,$base)
Copy-Item -LiteralPath (Join-Path $master 'sdkconfig.defaults.esp32c6.zigbee_rs') -Destination "$cfg.esp32c6" -Force
$env:ESP_IDF_TOOLS_INSTALL_DIR="custom:$esp"
$env:CARGO_WORKSPACE_DIR=$master
$env:CARGO_TARGET_DIR=Join-Path $build 'main'
$env:CARGO_PROFILE_RELEASE_OPT_LEVEL='s'
$env:ESP_IDF_SDKCONFIG_DEFAULTS="$cfg;$cfg.esp32c6"
$env:MCU='esp32c6'
$env:CMAKE_BUILD_PARALLEL_LEVEL='1'
if($Wamrc){$env:CRAB_WAMRC=(Resolve-Path $Wamrc).Path}
Push-Location $master
try {
  $features=if($MqttTransport){'transient4-control,zigbee-rs,c6-aot,mqtt-ota'}else{'transient4-control,zigbee-rs,c6-aot'};
  cargo +esp build --locked --offline --release --target riscv32imac-esp-espidf --features $features -j1
  if($LASTEXITCODE){throw 'Managed C6 build failed'}
  $elf=Join-Path $env:CARGO_TARGET_DIR 'riscv32imac-esp-espidf/release/crab-master-rs'
  espflash save-image --skip-update-check --chip esp32c6 --flash-mode dio --flash-freq 80mhz --flash-size 4mb $elf (Join-Path $out 'main.bin')
  if($LASTEXITCODE){throw 'Managed image conversion failed'}
  if((Get-Item (Join-Path $out 'main.bin')).Length -gt 0x260000){throw 'Managed main image exceeds slot'}
  $sdk=Join-Path $env:CARGO_TARGET_DIR 'riscv32imac-esp-espidf/release/build/esp-idf-sys-*'
  $tables=@(Get-ChildItem $sdk -Recurse -Filter partition-table.bin -File)
  if(!$tables){throw 'No generated partition table'}
  foreach($table in $tables){if((Get-FileHash $table.FullName).Hash -ne '4E8B0392660DE795ECBD6ADD2BDCB8A071319D60B19D308E7D7B50FEF229BF7C'){throw 'Generated table not pinned'}}
}finally{Pop-Location}
$rec=Join-Path $root 'specs/modular-master-ota/transient4-lab-recovery'
$recBuild=Join-Path $build 'recovery'
$env:IDF_PATH=Join-Path $esp 'esp-idf/v5.3.3'
$env:IDF_TOOLS_PATH=$esp
$env:IDF_PYTHON_ENV_PATH=Join-Path $esp 'python_env/idf5.3_py3.11_env'
$env:ESP_ROM_ELF_DIR=Join-Path $esp 'tools/esp-rom-elfs/20240305'
$env:IDF_COMPONENT_MANAGER='0';$env:PYTHONUTF8='1'
$env:PATH="$env:IDF_PYTHON_ENV_PATH/Scripts;$esp/tools/cmake/3.30.2/bin;$esp/tools/ninja/1.12.1;$esp/tools/riscv32-esp-elf/esp-13.2.0_20240530/riscv32-esp-elf/bin;$env:PATH"
$recDefaults=@('sdkconfig.defaults','sdkconfig.defaults.esp32c6','sdkconfig.defaults.mtls-compact')|ForEach-Object{Join-Path $rec $_}
if($MqttTransport){$recDefaults+=Join-Path $rec 'sdkconfig.defaults.mqtt-compact'}
Push-Location $rec
try {
  & "$env:IDF_PYTHON_ENV_PATH/Scripts/python.exe" "$env:IDF_PATH/tools/idf.py" -B $recBuild -D "SDKCONFIG=$recBuild/sdkconfig" -D "SDKCONFIG_DEFAULTS=$($recDefaults -join ';')" -D IDF_TARGET=esp32c6 -D TR4_MTLS_RECOVERY=1 -D TR4_PRODUCTION_RECOVERY=1 -D "TR4_MQTT_TRANSPORT=$([int]$MqttTransport.IsPresent)" -D TR4_MQTT_PROXY_SIZE_PROBE=0 build
  if($LASTEXITCODE){throw 'Compact Recovery build failed'}
  $config=[IO.File]::ReadAllText((Join-Path $recBuild 'sdkconfig'))
  foreach($flag in @('CONFIG_MBEDTLS_KEY_EXCHANGE_ECDHE_ECDSA=y','CONFIG_MBEDTLS_HAVE_TIME_DATE=y','# CONFIG_MBEDTLS_KEY_EXCHANGE_ECDHE_RSA is not set','# CONFIG_LWIP_IPV6 is not set','CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=y')){
    if(!$config.Contains($flag)){throw "Incorrect Recovery configuration: $flag"}
  }
  $image=Join-Path $recBuild 'crab_transient4_lab_recovery.bin'
  if((Get-Item $image).Length -gt 0xc0000){throw 'Recovery exceeds temporary slot'}
  if($MqttTransport){
    foreach($pair in @(@((Join-Path $out 'main.bin'),'CRAB_MQTT_OTA_MAIN_V1'),@($image,'CRAB_MQTT_OTA_RECOVERY_V1'))){if(![Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($pair[0])).Contains($pair[1])){throw 'MQTT OTA image marker missing'}}
  }
  Copy-Item -LiteralPath $image -Destination (Join-Path $out 'recovery.bin')
}finally{Pop-Location}
$boot=Join-Path $layout 'pinned-bootloader.bin';$table=Join-Path $layout 'pinned-partition-table.bin'
if((Get-FileHash $boot).Hash -ne '2666F6445DA681C5FF8161E155FA6513157E1F17062EEB90BD29ED82848700D0' -or
   (Get-FileHash $table).Hash -ne '4E8B0392660DE795ECBD6ADD2BDCB8A071319D60B19D308E7D7B50FEF229BF7C'){throw 'Pinned input mismatch'}
Copy-Item -LiteralPath $boot -Destination (Join-Path $out 'bootloader.bin')
Copy-Item -LiteralPath $table -Destination (Join-Path $out 'partition-table.bin')
$version=(Select-String -LiteralPath (Join-Path $master 'Cargo.toml') -Pattern '^version = "([^"]+)"$').Matches[0].Groups[1].Value
$version|Set-Content (Join-Path $out 'version.txt') -Encoding ascii
Get-ChildItem $out -File|ForEach-Object{Write-Output "$($_.Name) $($_.Length) $((Get-FileHash $_.FullName).Hash)"}
