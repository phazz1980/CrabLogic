param([switch]$FaultReset,[switch]$MtlsRecovery,[switch]$CompactMtls,[switch]$ProductionRecovery)
$fault=if($FaultReset){1}else{0}
$Chip='esp32c6'
$ErrorActionPreference='Stop'
$root=(Get-Location).Path
$src=Join-Path $root 'specs/modular-master-ota/transient4-lab-recovery'
if($ProductionRecovery -and (!$CompactMtls -or !$MtlsRecovery -or $FaultReset)){throw 'Production candidate requires compact mTLS and no synthetic fault mode'}
if($CompactMtls -and !$MtlsRecovery){throw 'compact profile requires mTLS recovery'}
$build=Join-Path $root $(if($ProductionRecovery){'.m/tlr6-prod'}elseif($CompactMtls){'.m/tlr6-mtls-compact'}elseif($MtlsRecovery){'.m/tlr6-mtls'}else{'.m/tlr6'})
$esp=Join-Path $root '.embuild/espressif'
$env:IDF_PATH=Join-Path $esp 'esp-idf/v5.3.3'
$env:IDF_TOOLS_PATH=$esp
$env:IDF_PYTHON_ENV_PATH=Join-Path $esp 'python_env/idf5.3_py3.11_env'
$env:ESP_ROM_ELF_DIR=Join-Path $esp 'tools/esp-rom-elfs/20240305'
$env:TEMP=Join-Path $root '.m/tmp'
$env:TMP=$env:TEMP
$env:PYTHONUTF8='1'
$env:CMAKE_BUILD_PARALLEL_LEVEL='1'
$env:IDF_COMPONENT_MANAGER='0'
$env:PATH="$esp/python_env/idf5.3_py3.11_env/Scripts;$esp/tools/cmake/3.30.2/bin;$esp/tools/ninja/1.12.1;$esp/tools/riscv32-esp-elf/esp-13.2.0_20240530/riscv32-esp-elf/bin;$env:PATH"
$python=Join-Path $env:IDF_PYTHON_ENV_PATH 'Scripts/python.exe'
$extra=@()
if($CompactMtls){$extra=@('-D',"SDKCONFIG_DEFAULTS=$src/sdkconfig.defaults;$src/sdkconfig.defaults.esp32c6;$src/sdkconfig.defaults.mtls-compact")}
Push-Location $src
try {
  & $python "$env:IDF_PATH/tools/idf.py" -B $build -D "SDKCONFIG=$build/sdkconfig" -D "IDF_TARGET=$Chip" -D "TR4_LAB_RESET_RESTORE=$fault" -D "TR4_MTLS_RECOVERY=$(if($MtlsRecovery){1}else{0})" -D "TR4_PRODUCTION_RECOVERY=$(if($ProductionRecovery){1}else{0})" @extra reconfigure
  if($LASTEXITCODE -ne 0){throw 'Configure failed'}
  & cmake --build $build --parallel 1
  if($LASTEXITCODE -ne 0){throw 'Build failed'}
  & $python "$env:IDF_PATH/tools/idf.py" -B $build size
  if($LASTEXITCODE -ne 0){throw 'Size failed'}
} finally { Pop-Location }
Get-Item "$build/crab_transient4_lab_recovery.bin","$build/crab_transient4_lab_recovery.elf","$build/crab_transient4_lab_recovery.map" | Select-Object FullName,Length
Get-FileHash "$build/crab_transient4_lab_recovery.bin","$build/sdkconfig" -Algorithm SHA256 | Format-List
