param(
  [Parameter(Mandatory=$true)][ValidatePattern('^c6-[0-9a-f]{12}$')][string]$Board,
  [ValidateSet('A','B')][string]$Variant='A',
  [switch]$FaultReset
)
$ErrorActionPreference='Stop'
$root=(Get-Location).Path
$src=Join-Path $root 'specs/modular-master-ota/transient4-bench/main'
$build=Join-Path $root '.m/t4a'
$final=if($Variant -eq 'A'){$build}else{Join-Path $root '.m/t4n'}
$fault=if($FaultReset){1}else{0}
$v=if($Variant -eq 'A'){1}else{2}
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
  & $python "$env:IDF_PATH/tools/idf.py" -B $build -D "SDKCONFIG=$build/sdkconfig" -D "IDF_TARGET=esp32c6" -D "TR4_BENCH_VARIANT=$v" -D "TR4_EXPECTED_BOARD=$Board" -D "TR4_LAB_RESET_RESTORE=$fault" reconfigure
  if($LASTEXITCODE -ne 0){throw 'Configure failed'}
  & cmake --build $build --parallel 1
  if($LASTEXITCODE -ne 0){throw 'Build failed'}
  & $python "$env:IDF_PATH/tools/idf.py" -B $build size
  if($LASTEXITCODE -ne 0){throw 'Size failed'}
} finally { Pop-Location }
New-Item -ItemType Directory -Force -Path $final | Out-Null
$suffix=$Variant.ToLowerInvariant()
foreach($ext in @('bin','elf','map')) {
  Copy-Item -LiteralPath "$build/crab_transient4_bench_main.$ext" -Destination "$final/main-$suffix.$ext" -Force
}
Copy-Item -LiteralPath "$build/sdkconfig" -Destination "$final/sdkconfig-$suffix" -Force
Copy-Item -LiteralPath "$build/partition_table/partition-table.bin" -Destination "$final/partition-$suffix.bin" -Force
Copy-Item -LiteralPath "$build/bootloader/bootloader.bin" -Destination "$final/bootloader-$suffix.bin" -Force
Get-Item "$final/main-$suffix.bin","$final/main-$suffix.elf","$final/main-$suffix.map" | Select FullName,Length
Get-FileHash "$final/main-$suffix.bin","$final/partition-$suffix.bin","$final/bootloader-$suffix.bin","$final/sdkconfig-$suffix" -Algorithm SHA256 | Format-List
