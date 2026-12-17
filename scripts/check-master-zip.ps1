param([Parameter(Mandatory)][string]$Archive, [Parameter(Mandatory)][string]$Stage)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$bundle = [System.IO.Compression.ZipFile]::OpenRead($Archive)
try {
    foreach ($chip in 'esp32', 'esp32c3', 'esp32c6', 'esp32s3') {
        foreach ($file in 'crab-master-rs.elf', 'info.toml', 'partitions.csv') {
            $relative = "firmware/$chip/$file"
            $entries = @($bundle.Entries | Where-Object { $_.FullName.Replace('\','/') -eq "CrabLogic/$relative" })
            if ($entries.Count -ne 1) { throw "Missing or duplicate $relative" }
            $stream = $entries[0].Open()
            try { $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
            finally { $stream.Dispose() }
            $expected = (Get-FileHash -LiteralPath (Join-Path $Stage $relative) -Algorithm SHA256).Hash
            if ($actual -ne $expected) { throw "ZIP hash mismatch for $relative" }
        }
    }
} finally { $bundle.Dispose() }
