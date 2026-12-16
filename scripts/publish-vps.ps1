# Публикация визитки и веб-демо CrabLogic на Ubuntu VPS.
#
# Перед первым запуском скопируйте deploy\vps.example.toml в deploy\vps.local.toml
# и заполните host (IP или хост VPS) и domain (ваш технический домен).
#
# Примеры запуска:
#   .\scripts\publish-vps.ps1                 # собрать на GitHub Actions и выложить на VPS
#   .\scripts\publish-vps.ps1 -DownloadLatest # скачать последний готовый артефакт с GitHub и выложить
#   .\scripts\publish-vps.ps1 -StaticOnly     # быстро обновить только визитку (docs/) и ui/dist/
#   .\scripts\publish-vps.ps1 -Archive path\to\crablogic-demo-linux-x86_64.tar.gz

param(
    [string]$VpsHost,
    [string]$User,
    [int]$Port = 0,
    [string]$Domain,
    [string]$Key,
    [string]$Ref,
    [string]$Archive,
    [switch]$DownloadLatest,
    [switch]$StaticOnly,
    [switch]$SkipUiBuild,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$configPath = Join-Path $root 'deploy\vps.local.toml'

function Fail([string]$Message) {
    Write-Host "ОШИБКА: $Message" -ForegroundColor Red
    exit 1
}

function Read-VpsConfig([string]$Path) {
    $cfg = @{}
    if (-not (Test-Path -LiteralPath $Path)) {
        return $cfg
    }
    foreach ($rawLine in (Get-Content -LiteralPath $Path -Encoding UTF8)) {
        $line = $rawLine.Trim()
        if ($line -eq '' -or $line.StartsWith('#')) {
            continue
        }
        if ($line -match '^([A-Za-z0-9_]+)\s*=\s*(.+)$') {
            $k = $Matches[1].ToLowerInvariant()
            $v = $Matches[2].Trim()
            if ($v -match '^"([^"]*)"\s*(?:#.*)?$') {
                $v = $Matches[1] -replace '\\\\', '\'
            } elseif ($v -match "^'([^']*)'\s*(?:#.*)?$") {
                $v = $Matches[1]
            } else {
                $v = ($v -replace '\s*#.*$', '').Trim()
            }
            $cfg[$k] = $v
        }
    }
    return $cfg
}

function Require-Tool([string]$Name, [string]$Hint) {
    if (-not (Get-Command $Name -ErrorAction SilentlyContinue)) {
        Fail "Не найдена программа '$Name'. $Hint"
    }
}

function Get-ScpArgs([int]$SshPort, [string]$KeyPath) {
    $list = @('-P', [string]$SshPort)
    if (-not [string]::IsNullOrWhiteSpace($KeyPath)) {
        $list += @('-i', $KeyPath)
    }
    return ,$list
}

function Get-SshArgs([int]$SshPort, [string]$KeyPath, [switch]$AllocateTty) {
    $list = @('-p', [string]$SshPort)
    if ($AllocateTty) {
        $list += '-t'
    }
    if (-not [string]::IsNullOrWhiteSpace($KeyPath)) {
        $list += @('-i', $KeyPath)
    }
    return ,$list
}

function Invoke-RemoteBash([string[]]$SshArgs, [string]$Target, [string]$Script, [bool]$UseSudo) {
    $lfScript = $Script -replace "`r`n", "`n"
    $b64 = [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes($lfScript))
    $tmpRemote = '/tmp/crablogic-remote-' + [guid]::NewGuid().ToString('N').Substring(0, 12) + '.sh'
    $runPrefix = if ($UseSudo) { 'sudo ' } else { '' }
    # Передача через base64 без кавычек обходит потерю внутренних " в Windows PowerShell 5.1 при вызове ssh.exe.
    $remoteCmd = "echo $b64 | base64 -d > $tmpRemote && ${runPrefix}bash $tmpRemote; rc=`$?; rm -f $tmpRemote; exit `$rc"
    & ssh @SshArgs $Target $remoteCmd
    return $LASTEXITCODE
}

# Загрузка настроек из deploy\vps.local.toml (аргументы командной строки имеют приоритет).
$cfg = Read-VpsConfig $configPath
if ([string]::IsNullOrWhiteSpace($VpsHost) -and $cfg.ContainsKey('host')) { $VpsHost = $cfg['host'] }
if ([string]::IsNullOrWhiteSpace($User) -and $cfg.ContainsKey('user')) { $User = $cfg['user'] }
if ($Port -le 0 -and $cfg.ContainsKey('port')) {
    $parsedPort = 0
    if ([int]::TryParse($cfg['port'], [ref]$parsedPort)) { $Port = $parsedPort }
}
if ([string]::IsNullOrWhiteSpace($Domain) -and $cfg.ContainsKey('domain')) { $Domain = $cfg['domain'] }
if ([string]::IsNullOrWhiteSpace($Key) -and $cfg.ContainsKey('key')) { $Key = $cfg['key'] }
if ([string]::IsNullOrWhiteSpace($Ref) -and $cfg.ContainsKey('ref')) { $Ref = $cfg['ref'] }

if ([string]::IsNullOrWhiteSpace($User)) { $User = 'root' }
if ($Port -le 0) { $Port = 22 }
if ([string]::IsNullOrWhiteSpace($Ref)) {
    $branch = & git -C $root rev-parse --abbrev-ref HEAD 2>$null
    if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($branch) -and $branch.Trim() -ne 'HEAD') {
        $Ref = $branch.Trim()
    } else {
        $Ref = 'main'
    }
}

if ([string]::IsNullOrWhiteSpace($VpsHost) -or $VpsHost -eq '1.2.3.4' -or [string]::IsNullOrWhiteSpace($Domain) -or $Domain -eq 'your-tech-domain.example') {
    Write-Host ''
    Write-Host 'Не заданы параметры VPS (host и domain).' -ForegroundColor Yellow
    Write-Host '1. Скопируйте шаблон:' -ForegroundColor White
    Write-Host '     copy deploy\vps.example.toml deploy\vps.local.toml' -ForegroundColor Cyan
    Write-Host '2. Укажите в deploy\vps.local.toml ваш IP/хост и технический домен,' -ForegroundColor White
    Write-Host '   либо передайте их параметрами: -VpsHost <ip> -Domain <домен>' -ForegroundColor White
    Write-Host ''
    exit 1
}

if ($Domain -match '[\s''";|&$`<>()]') {
    Fail "Некорректное имя домена: '$Domain'"
}

if (-not [string]::IsNullOrWhiteSpace($Key)) {
    if ($Key.StartsWith('~/') -or $Key.StartsWith('~\')) {
        $Key = Join-Path $env:USERPROFILE $Key.Substring(2)
    } elseif (-not [System.IO.Path]::IsPathRooted($Key)) {
        $candidate = Join-Path $root $Key
        if (Test-Path -LiteralPath $candidate) { $Key = $candidate }
    }
    if (-not (Test-Path -LiteralPath $Key)) {
        Fail "Файл SSH-ключа не найден: $Key"
    }
}

$modeCount = 0
if (-not [string]::IsNullOrWhiteSpace($Archive)) { $modeCount += 1 }
if ($DownloadLatest) { $modeCount += 1 }
if ($StaticOnly) { $modeCount += 1 }
if ($modeCount -gt 1) {
    Fail 'Укажите только один режим: -Archive, -DownloadLatest или -StaticOnly.'
}

Require-Tool 'ssh' 'Включите встроенный OpenSSH Client в Windows.'
Require-Tool 'scp' 'Включите встроенный OpenSSH Client в Windows.'

if ([string]::IsNullOrWhiteSpace($Archive) -and (-not $StaticOnly)) {
    Require-Tool 'gh' 'Установите GitHub CLI (https://cli.github.com) и выполните gh auth login.'
}
if ($StaticOnly) {
    Require-Tool 'tar' 'Нужна утилита tar (встроена в Windows 10/11).'
    if (-not $SkipUiBuild) {
        Require-Tool 'npm' 'Установите Node.js (npm) или запустите с -SkipUiBuild.'
    }
}

$target = "${User}@${VpsHost}"
$needSudo = ($User -ne 'root')
$scpArgs = Get-ScpArgs -SshPort $Port -KeyPath $Key
$sshArgs = Get-SshArgs -SshPort $Port -KeyPath $Key -AllocateTty:$needSudo

$tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ('crab-vps-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null

try {
    if ($StaticOnly) {
        Write-Host '== Режим -StaticOnly: обновление визитки (docs/) и интерфейса (ui/dist/) ==' -ForegroundColor Cyan

        if (-not $SkipUiBuild) {
            Write-Host '==> Сборка ui/dist (npm --prefix ui run build)' -ForegroundColor Cyan
            Push-Location $root
            try {
                & npm --prefix ui run build
                if ($LASTEXITCODE -ne 0) { Fail 'Сборка ui/dist завершилась с ошибкой.' }
            } finally {
                Pop-Location
            }
        }

        $docsDir = Join-Path $root 'docs'
        $uiDistDir = Join-Path $root 'ui\dist'
        if (-not (Test-Path -LiteralPath (Join-Path $docsDir 'index.html'))) {
            Fail "Не найден файл $docsDir\index.html"
        }
        if (-not (Test-Path -LiteralPath (Join-Path $uiDistDir 'index.html'))) {
            Fail "Не найден собранный интерфейс $uiDistDir\index.html"
        }

        $stageDir = Join-Path $tmpDir 'stage'
        New-Item -ItemType Directory -Path $stageDir -Force | Out-Null
        Copy-Item -Path $docsDir -Destination (Join-Path $stageDir 'docs') -Recurse -Force
        Copy-Item -Path $uiDistDir -Destination (Join-Path $stageDir 'ui') -Recurse -Force

        Push-Location $tmpDir
        try {
            & tar -czf 'crablogic-static.tar.gz' -C 'stage' 'docs' 'ui'
            if ($LASTEXITCODE -ne 0) { Fail "tar завершился с кодом $LASTEXITCODE" }
        } finally {
            Pop-Location
        }
        $staticTar = Join-Path $tmpDir 'crablogic-static.tar.gz'

        Write-Host "==> Загрузка статики на $target..." -ForegroundColor Cyan
        & scp @scpArgs $staticTar "${target}:/tmp/crablogic-static.tar.gz"
        if ($LASTEXITCODE -ne 0) { Fail 'Не удалось скопировать статику на VPS через scp.' }

        Write-Host '==> Обновление /opt/crablogic-demo и перезапуск сервиса...' -ForegroundColor Cyan
        $remoteScript = @'
set -e
trap 'rm -f /tmp/crablogic-static.tar.gz' EXIT
test -d /opt/crablogic-demo
rm -rf /opt/crablogic-demo/docs /opt/crablogic-demo/ui
tar -xzf /tmp/crablogic-static.tar.gz -C /opt/crablogic-demo
chown -R crablogic:crablogic /opt/crablogic-demo/docs /opt/crablogic-demo/ui
systemctl restart crablogic-demo
ok=0
for _ in 1 2 3 4 5 6 7 8 9 10; do
  if curl -fsS http://127.0.0.1:8090/healthz; then
    ok=1
    break
  fi
  sleep 1
done
[ "$ok" -eq 1 ]
'@
        $rc = Invoke-RemoteBash -SshArgs $sshArgs -Target $target -Script $remoteScript -UseSudo:$needSudo
        if ($rc -ne 0) { Fail 'Ошибка при обновлении статики на VPS.' }
    } else {
        $archivePath = ''

        if (-not [string]::IsNullOrWhiteSpace($Archive)) {
            if (-not (Test-Path -LiteralPath $Archive)) {
                Fail "Архив не найден: $Archive"
            }
            $archivePath = (Resolve-Path -LiteralPath $Archive).Path
            Write-Host "==> Используется локальный архив: $archivePath" -ForegroundColor Cyan
        } elseif ($DownloadLatest) {
            Write-Host '==> Поиск последнего успешного запуска Demo Server (Linux) на GitHub...' -ForegroundColor Cyan
            Push-Location $root
            try {
                $runsJson = & gh run list --workflow demo-server.yml --status success --limit 1 --json databaseId,headBranch,createdAt
                if ($LASTEXITCODE -ne 0) { Fail 'Не удалось получить список запусков GitHub Actions.' }
                $runs = @($runsJson | ConvertFrom-Json)
                if ($runs.Count -eq 0 -or -not $runs[0].databaseId) {
                    Fail 'Успешные запуски workflow demo-server.yml на GitHub не найдены. Запустите без -DownloadLatest.'
                }
                $runId = [string]$runs[0].databaseId
                Write-Host "==> Скачивание артефакта из запуска #$runId (ветка $($runs[0].headBranch))..." -ForegroundColor Cyan
                & gh run download $runId -n 'crablogic-demo-linux-x86_64' -D $tmpDir
                if ($LASTEXITCODE -ne 0) { Fail "Не удалось скачать артефакт запуска #$runId." }
            } finally {
                Pop-Location
            }
            $foundArchive = Get-ChildItem -LiteralPath $tmpDir -Recurse -Filter '*.tar.gz' | Select-Object -First 1
            if (-not $foundArchive) {
                Fail "В скачанном артефакте не найден файл .tar.gz (каталог $tmpDir)."
            }
            $archivePath = $foundArchive.FullName
        } else {
            Push-Location $root
            try {
                if (-not $Force) {
                    $dirty = & git status --porcelain
                    if ($LASTEXITCODE -ne 0) { Fail 'Ошибка выполнения git status.' }
                    if (-not [string]::IsNullOrWhiteSpace(($dirty -join ''))) {
                        Write-Host 'В рабочей копии есть незакоммиченные изменения:' -ForegroundColor Yellow
                        $dirty | Select-Object -First 15 | ForEach-Object { Write-Host "  $_" }
                        Fail 'GitHub Actions собирает код из ветки на GitHub. Закоммитьте и сделайте git push, либо используйте -Force (собрать текущий push на GitHub) или -StaticOnly (обновить только локальную статику).'
                    }
                    & git rev-parse --verify "origin/$Ref" 2>$null | Out-Null
                    if ($LASTEXITCODE -eq 0) {
                        $aheadText = & git rev-list --count "origin/$Ref..HEAD"
                        if ($LASTEXITCODE -eq 0) {
                            $aheadCount = 0
                            if ([int]::TryParse(($aheadText | Select-Object -First 1), [ref]$aheadCount) -and $aheadCount -gt 0) {
                                Fail "В ветке '$Ref' есть $aheadCount неотправленных коммитов (git push). Отправьте их на GitHub или используйте -Force."
                            }
                        }
                    }
                }

                $prevJson = & gh run list --workflow demo-server.yml --limit 1 --json databaseId
                if ($LASTEXITCODE -ne 0) { Fail 'Не удалось проверить текущие запуски demo-server.yml (проверьте gh auth status).' }
                $prevRuns = @($prevJson | ConvertFrom-Json)
                $prevId = 0L
                if ($prevRuns.Count -gt 0 -and $prevRuns[0].databaseId) {
                    $prevId = [long]$prevRuns[0].databaseId
                }

                Write-Host "==> Запуск сборки Demo Server (Linux) на ветке '$Ref'..." -ForegroundColor Cyan
                & gh workflow run demo-server.yml --ref $Ref
                if ($LASTEXITCODE -ne 0) { Fail 'Не удалось запустить workflow demo-server.yml.' }

                Write-Host '==> Ожидание появления нового запуска на GitHub Actions...' -ForegroundColor Cyan
                $runId = $null
                for ($i = 0; $i -lt 30; $i++) {
                    Start-Sleep -Seconds 3
                    $listJson = & gh run list --workflow demo-server.yml --branch $Ref --event workflow_dispatch --limit 5 --json databaseId,status
                    if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace(($listJson -join ''))) {
                        $candidates = @($listJson | ConvertFrom-Json)
                        $match = $candidates | Where-Object { [long]$_.databaseId -gt $prevId } | Select-Object -First 1
                        if ($match) {
                            $runId = [string]$match.databaseId
                            break
                        }
                    }
                }
                if (-not $runId) {
                    Fail 'Новый запуск GitHub Actions не появился за 90 секунд. Проверьте вкладку Actions на GitHub.'
                }

                Write-Host "==> Наблюдение за сборкой #$runId..." -ForegroundColor Cyan
                & gh run watch $runId --exit-status
                if ($LASTEXITCODE -ne 0) { Fail "Сборка #$runId на GitHub Actions завершилась с ошибкой." }

                Write-Host "==> Скачивание артефакта сборки #$runId..." -ForegroundColor Cyan
                & gh run download $runId -n 'crablogic-demo-linux-x86_64' -D $tmpDir
                if ($LASTEXITCODE -ne 0) { Fail "Не удалось скачать артефакт сборки #$runId." }
            } finally {
                Pop-Location
            }

            $foundArchive = Get-ChildItem -LiteralPath $tmpDir -Recurse -Filter '*.tar.gz' | Select-Object -First 1
            if (-not $foundArchive) {
                Fail "В скачанном артефакте не найден архив .tar.gz."
            }
            $archivePath = $foundArchive.FullName
        }

        Write-Host "==> Загрузка архива на $target..." -ForegroundColor Cyan
        & scp @scpArgs $archivePath "${target}:/tmp/crablogic-demo-linux-x86_64.tar.gz"
        if ($LASTEXITCODE -ne 0) { Fail 'Не удалось загрузить архив на VPS через scp.' }

        Write-Host "==> Установка и перезапуск сервиса на VPS ($Domain)..." -ForegroundColor Cyan
        $remoteScript = @'
set -e
trap 'rm -f /tmp/crablogic-install.sh /tmp/crablogic-demo-linux-x86_64.tar.gz' EXIT
inst=$(tar -tzf /tmp/crablogic-demo-linux-x86_64.tar.gz | grep -m1 'deploy/install-ubuntu\.sh$')
tar -xOzf /tmp/crablogic-demo-linux-x86_64.tar.gz "$inst" > /tmp/crablogic-install.sh
chmod +x /tmp/crablogic-install.sh
bash /tmp/crablogic-install.sh '__DOMAIN__' /tmp/crablogic-demo-linux-x86_64.tar.gz
'@
        $remoteScript = $remoteScript.Replace('__DOMAIN__', $Domain)
        $rc = Invoke-RemoteBash -SshArgs $sshArgs -Target $target -Script $remoteScript -UseSudo:$needSudo
        if ($rc -ne 0) { Fail 'Ошибка установки или запуска на VPS.' }
    }

    Write-Host ''
    Write-Host "==> Проверка HTTPS https://$Domain/healthz..." -ForegroundColor Cyan
    try {
        $health = Invoke-RestMethod -Uri "https://$Domain/healthz" -TimeoutSec 10
        Write-Host ('HTTPS OK: ' + ($health | ConvertTo-Json -Compress)) -ForegroundColor Green
    } catch {
        Write-Host "Предупреждение: не удалось проверить https://$Domain/healthz прямо сейчас ($($_.Exception.Message))." -ForegroundColor Yellow
        Write-Host 'Если домен подключён впервые, выпуск сертификата Caddy может занять ещё 10–30 секунд.' -ForegroundColor Yellow
    }

    Write-Host ''
    Write-Host 'Публикация завершена!' -ForegroundColor Green
    Write-Host "  Визитка: https://$Domain/" -ForegroundColor Cyan
    Write-Host "  Демо:    https://$Domain/demo/" -ForegroundColor Cyan
} finally {
    Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
