param(
  [Parameter(Mandatory)][string]$BinRoot,
  [Parameter(Mandatory)][string]$MasterRoot,
  [Parameter(Mandatory)][string]$ToolsRoot,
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
  "Bundled controller master: $master. Existing boards are not automatically flashed."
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
  $target = Join-Path $stage "firmware/$chip"
  New-Item -ItemType Directory -Path $target -Force | Out-Null
  Copy-Item -LiteralPath $elf -Destination $target
  $table = if($chip -eq 'esp32c6'){'partitions.esp32c6.csv'}else{'partitions.csv'}
  Copy-Item -LiteralPath (Join-Path $root "firmware/master-rs/$table") -Destination (Join-Path $target 'partitions.csv')
  $info = @("version = ""$master""","modcaps = ""$caps""") -join "`n"
  [IO.File]::WriteAllText((Join-Path $target 'info.toml'), $info + [Environment]::NewLine)
}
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
