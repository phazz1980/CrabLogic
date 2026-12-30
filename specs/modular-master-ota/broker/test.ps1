$ErrorActionPreference = 'Stop'
$dir = Join-Path ([IO.Path]::GetTempPath()) ('crab-mqtt-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $dir | Out-Null
$broker = $null
$old = $env:CRAB_MQTT_TEST_DIR
try {
    $openssl = (Get-Command openssl -ErrorAction SilentlyContinue).Source
    if (!$openssl) { $openssl = 'C:\Program Files\Git\usr\bin\openssl.exe' }
    function Invoke-TestOpenSsl([string[]] $Arguments) {
        & $openssl @Arguments 2>$null
        if ($LASTEXITCODE -ne 0) { throw "OpenSSL: $LASTEXITCODE" }
    }
    Push-Location $dir
    try {
        Invoke-TestOpenSsl @('req','-x509','-newkey','rsa:2048','-nodes','-keyout','ca.key','-out','ca.crt','-days','1','-subj','/CN=CrabTestCA')
        foreach ($name in @('server','device','device2','unknown','publisher')) {
            $subject = if ($name -eq 'server') { 'localhost' } else { $name }
            Invoke-TestOpenSsl @('req','-new','-newkey','rsa:2048','-nodes','-keyout',"$name.key",'-out',"$name.csr",'-subj',"/CN=$subject")
            $extensions = if ($name -eq 'server') {
                "subjectAltName=DNS:localhost,IP:127.0.0.1`nextendedKeyUsage=serverAuth"
            } else { 'extendedKeyUsage=clientAuth' }
            [IO.File]::WriteAllText((Join-Path $dir 'extensions.cnf'), $extensions)
            Invoke-TestOpenSsl @('x509','-req','-in',"$name.csr",'-CA','ca.crt','-CAkey','ca.key','-CAcreateserial','-out',"$name.crt",'-days','1','-extfile','extensions.cnf')
        }
    } finally { Pop-Location }
    $env:CRAB_MQTT_TEST_DIR = $dir
    $fixture = Join-Path $PSScriptRoot 'fixture.cjs'
    $broker = Start-Process -FilePath (Get-Command node).Source -ArgumentList @("`"$fixture`"") -WindowStyle Hidden -PassThru
    for ($i=0; $i -lt 100 -and !(Test-Path (Join-Path $dir 'port')); $i++) {
        if ($broker.HasExited) { throw 'Broker stopped' }
        Start-Sleep -Milliseconds 100
    }
    if (!(Test-Path (Join-Path $dir 'port'))) { throw 'Broker startup timeout' }
    & cargo test --offline -j 1 -p crab-update-host --test mqtt tls_broker_signed_push_reconnect -- --ignored --exact --nocapture
    if ($LASTEXITCODE -ne 0) { throw "Cargo: $LASTEXITCODE" }
    if (!(Test-Path (Join-Path $dir 'reconnected'))) { throw 'Reconnect was not observed' }
    & cargo test --offline -j 1 -p crab-update-host --test mqtt_discovery tls_broker_discovers_multiple_boards -- --ignored --exact --nocapture
    if ($LASTEXITCODE -ne 0) { throw "MQTT discovery: $LASTEXITCODE" }
} finally {
    if ($broker -and !$broker.HasExited) { Stop-Process -Id $broker.Id }
    $env:CRAB_MQTT_TEST_DIR = $old
    # Remove only the freshly created, explicitly verified temporary directory.
    $resolved = [IO.Path]::GetFullPath($dir)
    $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
    if ($resolved.StartsWith($tempRoot, [StringComparison]::OrdinalIgnoreCase) -and
        [IO.Path]::GetFileName($resolved) -match '^crab-mqtt-[0-9a-f]{32}$') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
