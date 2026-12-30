param([ValidateSet('signed','hash-only')][string]$Mode='signed')
$Chip='esp32c6'
$Signed=if($Mode -eq 'signed'){'ON'}else{'OFF'}
$ErrorActionPreference='Stop'
$root=(Get-Location).Path
$src=Join-Path $root 'specs/modular-master-ota/recovery4-tcp'
$build=Join-Path $root $(if($Mode -eq 'signed'){'.m/rt6s'}else{'.m/rt6h'})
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
Push-Location $src
try {
  & $python "$env:IDF_PATH/tools/idf.py" -B $build -D "SDKCONFIG=$build/sdkconfig" -D "IDF_TARGET=$Chip" -D "PROBE_SIGNED=$Signed" reconfigure
  if($LASTEXITCODE -ne 0){throw 'Configure failed'}
  & cmake --build $build --parallel 1
  if($LASTEXITCODE -ne 0){throw 'Build failed'}
  & $python "$env:IDF_PATH/tools/idf.py" -B $build size
  if($LASTEXITCODE -ne 0){throw 'Size failed'}
} finally { Pop-Location }
Get-Item "$build/crab_recovery4_tcp_probe.bin","$build/crab_recovery4_tcp_probe.elf","$build/crab_recovery4_tcp_probe.map" | Select-Object FullName,Length
Get-FileHash "$build/crab_recovery4_tcp_probe.bin","$build/sdkconfig" -Algorithm SHA256 | Format-List
