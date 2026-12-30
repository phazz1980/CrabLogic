param([Parameter(Mandatory=$true)][string]$Bundle)
$ErrorActionPreference='Stop'
$root=(Resolve-Path (Join-Path $PSScriptRoot '../../../..')).Path
$dir=(Resolve-Path -LiteralPath $Bundle).Path
if ($dir.StartsWith($root + [IO.Path]::DirectorySeparatorChar,[StringComparison]::OrdinalIgnoreCase) -or $dir -eq $root) { throw 'Private lab bundle must be outside source checkout' }
if (Test-Path -LiteralPath (Join-Path $dir 'ota-anchor-nvs.bin')) { throw 'Refuse replacing existing lab NVS image' }
$esp=Join-Path $root '.embuild/espressif'
$python=Join-Path $esp 'python_env/idf5.3_py3.11_env/Scripts/python.exe'
$gen=Join-Path $esp 'esp-idf/v5.3.3/components/nvs_flash/nvs_partition_generator/nvs_partition_gen.py'
$env:TEMP=Join-Path $root 'target/tmp';$env:TMP=$env:TEMP
Push-Location -LiteralPath $dir
try {
    # Never create a default NVS image; these lab-only keys all live in
    # dedicated ota_anchor partition (0x334000/0x6000).
    & $python -c "import pathlib,struct,binascii; p=pathlib.Path('.'); s=(p/'seed.bin').read_bytes(); a=(p/'anchor.bin').read_bytes(); k=(p/'device.key').read_bytes(); b=(p/'boot.bin').read_bytes(); assert len(s)==544 and s[:8]==b'TR4LABS1' and struct.unpack_from('<I',s,540)[0]==binascii.crc32(s[:540]); assert len(a)==56 and a[:4]==b'CTA1' and struct.unpack_from('<I',a,52)[0]==binascii.crc32(a[:52]); assert len(k)==32 and len(b)==8 and b==s[532:540]; assert (p/'nvs-anchor.csv').read_text()=='key,type,encoding,value\ntr4lab,namespace,,\nseed,file,binary,seed.bin\ndevice,file,binary,device.key\nboot,data,u64,'+str(int.from_bytes(b,'little'))+'\nt4anchor,namespace,,\nanchor,file,binary,anchor.bin\n'"
    if ($LASTEXITCODE -ne 0) { throw 'Invalid lab seed/anchor/CSV' }
    & $python $gen generate nvs-anchor.csv ota-anchor-nvs.bin 0x6000 --version 2 --outdir .
    if ($LASTEXITCODE -ne 0) { throw 'NVS generator failed' }
    if ((Get-Item -LiteralPath 'ota-anchor-nvs.bin').Length -ne 0x6000) { throw 'Wrong dedicated NVS size' }
    # Generator output stores these unencrypted lab blobs. Verify exact
    # data presence without printing or exporting any private bytes.
    & $python -c "import pathlib; p=pathlib.Path('.'); b=(p/'ota-anchor-nvs.bin').read_bytes(); assert len(b)==0x6000; assert all((p/x).read_bytes() in b for x in ['seed.bin','device.key','anchor.bin']); assert all(x in b for x in [b'tr4lab',b't4anchor',b'boot'])"
    if ($LASTEXITCODE -ne 0) { throw 'Dedicated NVS data readback verification failed' }
    Write-Output 'Dedicated ota_anchor image generated and checked: offset 0x334000 size 0x6000. No board touched.'
} finally { Pop-Location }
