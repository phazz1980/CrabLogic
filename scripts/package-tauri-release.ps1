param(
  [Parameter(Mandatory)][string]$BinRoot,
  [Parameter(Mandatory)][string]$MasterRoot,
  [Parameter(Mandatory)][string]$ToolsRoot,
  [Parameter(Mandatory)][string]$ManagedRoot,
  [Parameter(Mandatory)][string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = (Select-String -LiteralPath (Join-Path $root 'Cargo.toml') -Pattern '^version = "([^"]+)"$').Matches[0].Groups[1].Value
$master = (Select-String -LiteralPath (Join-Path $root 'firmware/master-rs/Cargo.toml') -Pattern '^version = "([^"]+)"$').Matches[0].Groups[1].Value
$bin = (Resolve-Path -LiteralPath $BinRoot).Path
$images = (Resolve-Path -LiteralPath $MasterRoot).Path
$tools = (Resolve-Path -LiteralPath $ToolsRoot).Path
$out = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Path $out -Force | Out-Null
$archive = Join-Path $out "CrabLogic-tauri-$version.zip"
if(Test-Path -LiteralPath $archive) { throw "Archive already exists: $archive" }
$stage = Join-Path $out ("stage-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage | Out-Null
foreach ($file in 'crablogic-tauri.exe','crablogic.exe','crablogic-mcp.exe','crablogic-pdf.exe','crablogic-web.exe') {
  Copy-Item -LiteralPath (Join-Path $bin $file) -Destination $stage
}
foreach ($file in 'LICENSE','THIRD_PARTY_NOTICES.md') {
  Copy-Item -LiteralPath (Join-Path $root $file) -Destination $stage
}
foreach ($subdir in 'library','help','examples','licenses') {
  & robocopy (Join-Path $root $subdir) (Join-Path $stage $subdir) /E /XD .crab .flp .git target node_modules /R:1 /W:1 /NFL /NDL /NJH /NJS /NP | Out-Null
  if($LASTEXITCODE -ge 8) { throw "Unable to copy $subdir" }
}
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'run-console.cmd') -Destination $stage
@(
  "CrabLogic $version (Windows x64)",
  'Start crablogic-tauri.exe. Unzip the complete archive before starting.',
  "Bundled controller master: $master. Project upload checks the master and updates it over USB when required. Launching the editor never flashes a board."
) | Set-Content -LiteralPath (Join-Path $stage 'README.txt') -Encoding utf8
& (Join-Path $PSScriptRoot 'copy-skills.ps1') -Dest $stage
foreach($tool in 'wamrc-2.4.5','wamrc-esp-2.4.5') {
  $exe = Join-Path $tools "$tool/wamrc.exe"
  if(!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Missing pinned tool $exe" }
  $target = Join-Path $stage "tools/$tool"
  New-Item -ItemType Directory -Path $target -Force | Out-Null
  Copy-Item -LiteralPath $exe -Destination $target
  foreach ($dll in 'msvcp140.dll','vcruntime140.dll','vcruntime140_1.dll') {
    $runtime = Join-Path $tools "$tool/$dll"
    if (Test-Path -LiteralPath $runtime -PathType Leaf) {
      Copy-Item -LiteralPath $runtime -Destination $target
    }
  }
}
$board = Get-Content -Raw -LiteralPath (Join-Path $root 'firmware/master-rs/src/board/mod.rs')
foreach($chip in 'esp32','esp32s3','esp32c3','esp32c6'){
  $architectures = @{esp32='xtensa-esp32';esp32s3='xtensa-esp32s3';esp32c3='rv32imc';esp32c6='esp32c6'}
  $caps = [regex]::Match($board, 'const MODCAPS: &str = "([^"]*,' + [regex]::Escape($architectures[$chip]) + ')"').Groups[1].Value
  $elf = Join-Path $images "$chip/crab-master-rs.elf"
  & node (Join-Path $PSScriptRoot 'check-master.cjs') $elf $chip $master $caps
  if($LASTEXITCODE) { throw "Invalid $chip ELF" }
  # C6 appends this capability at runtime after checking the linked WAMR component.
  if($chip -eq 'esp32c6') { $caps += ',aot' }
  $target = Join-Path $stage "firmware/$chip"
  New-Item -ItemType Directory -Path $target -Force | Out-Null
  Copy-Item -LiteralPath $elf -Destination $target
  $table = if($chip -eq 'esp32c6'){'partitions.esp32c6.csv'}else{'partitions.csv'}
  Copy-Item -LiteralPath (Join-Path $root "firmware/master-rs/$table") -Destination (Join-Path $target 'partitions.csv')
  $info = @("version = ""$master""","modcaps = ""$caps""") -join "`n"
  [IO.File]::WriteAllText((Join-Path $target 'info.toml'), $info + [Environment]::NewLine)
}
# C6 4MiB transient OTA assets are separate from the ordinary USB ELF.
# Copy only curated public binaries: no private enrollment data or TLS keys.
$managed=(Resolve-Path -LiteralPath $ManagedRoot).Path
$target=Join-Path $stage 'firmware/esp32c6-ota'
New-Item -ItemType Directory -Path $target | Out-Null
if((Get-Content -LiteralPath (Join-Path $managed 'version.txt') -Raw).Trim() -ne $master) { throw 'Managed C6 version mismatch' }
$limits=@{'main.bin'=0x260000;'recovery.bin'=0xc0000;'bootloader.bin'=22368;'partition-table.bin'=3072}
foreach($entry in $limits.GetEnumerator()) {
    $path=Join-Path $managed $entry.Key
    $bytes=[IO.File]::ReadAllBytes($path)
    if($bytes.Length -eq 0 -or $bytes.Length -gt $entry.Value) { throw "Managed asset does not fit: $($entry.Key)" }
    if($entry.Key -in 'main.bin','recovery.bin' -and ($bytes[0] -ne 0xe9 -or $bytes.Length % 16)) { throw "Invalid ESP app: $($entry.Key)" }
    Copy-Item -LiteralPath $path -Destination $target
}
if((Get-FileHash (Join-Path $target 'bootloader.bin')).Hash -ne '2666F6445DA681C5FF8161E155FA6513157E1F17062EEB90BD29ED82848700D0' -or
   (Get-FileHash (Join-Path $target 'partition-table.bin')).Hash -ne '4E8B0392660DE795ECBD6ADD2BDCB8A071319D60B19D308E7D7B50FEF229BF7C') {
    throw 'Managed C6 pinned bootloader/table mismatch'
}
Copy-Item -LiteralPath (Join-Path $managed 'version.txt') -Destination $target
Add-Content -LiteralPath (Join-Path $stage 'README.txt') -Value 'ESP32-C6 4 MiB: explicitly confirm initial USB OTA preparation; the editor backs up flash and migrates modules before network core updates. The local OTA profile does not travel with a project.'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$tmp = "$archive." + [guid]::NewGuid().ToString('N') + ".new"
[System.IO.Compression.ZipFile]::CreateFromDirectory($stage, $tmp, [System.IO.Compression.CompressionLevel]::Optimal, $false)
$zip = [System.IO.Compression.ZipFile]::OpenRead($tmp)
try {
  $expected = @{}
  foreach($file in Get-ChildItem -LiteralPath $stage -Recurse -Force -File) {
    $rel = $file.FullName.Substring($stage.Length + 1).Replace('\','/')
    $expected.Add($rel, (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash)
  }
  foreach($entry in $zip.Entries) {
    $rel = $entry.FullName.Replace('\','/')
    if($rel.EndsWith('/')) { continue }
    if(!$expected.ContainsKey($rel)) { throw "Unexpected or duplicate file in ZIP: $rel" }
    $stream=$entry.Open()
    try { $actual=(Get-FileHash -InputStream $stream -Algorithm SHA256).Hash } finally { $stream.Dispose() }
    if($actual -ne $expected[$rel]) { throw "ZIP bytes changed: $rel" }
    $expected.Remove($rel)
  }
  if($expected.Count -ne 0) { throw "ZIP omitted $($expected.Count) files" }
} finally { $zip.Dispose() }
[IO.File]::Move($tmp, $archive)
$hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$archive.sha256", "$hash  $([IO.Path]::GetFileName($archive))" + [Environment]::NewLine)
Write-Output "$hash  $archive"
