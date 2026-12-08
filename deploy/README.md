# Развёртывание визитки и веб-демо CrabLogic на Ubuntu VPS

Рассчитано на минимальный VPS (**Ubuntu 22.04/24.04, 1 ГБ ОЗУ, 10 ГБ диска**):

- На самом VPS **ничего не компилируется** и не ставится Docker — только готовый Linux-бинарь `crablogic-server` (~15 МБ), статика и Caddy (авто-HTTPS через Let's Encrypt).
- Занято на диске: ~40–60 МБ.
- ОЗУ в простое: ~25–45 МБ (`crablogic-server` + `caddy`).
- Каждый посетитель `/demo/` получает изолированную гостевую сессию в памяти (автоочистка через 20 мин простоя, лимит 64 сессии и 10 одновременных симуляций).

## 1. Быстрая публикация с Windows (одна команда)

Скрипт `scripts/publish-vps.ps1` сам запускает сборку Linux-архива в GitHub Actions, скачивает артефакт, копирует его на VPS по `scp` и запускает установку/обновление.

1. Один раз скопируйте шаблон конфигурации (файл `deploy/vps.local.toml` добавлен в `.gitignore`):
   ```powershell
   copy deploy\vps.example.toml deploy\vps.local.toml
   ```
   Укажите в `deploy\vps.local.toml` IP/хост VPS (`host`), пользователя (`user`), порт SSH (`port`) и ваш технический домен (`domain`).
2. Запускайте публикацию из корня репозитория (после `git push`):
   ```powershell
   .\scripts\publish-vps.ps1
   ```

Полезные режимы скрипта:
- `.\scripts\publish-vps.ps1 -DownloadLatest` — скачать последний уже собранный артефакт с GitHub Actions и выложить без новой сборки.
- `.\scripts\publish-vps.ps1 -StaticOnly` — быстро пересобрать `ui/dist` и обновить на VPS только визитку (`docs/`) и фронтенд (`ui/`), без пересборки Rust-бинаря.
- `.\scripts\publish-vps.ps1 -Archive путь\к\crablogic-demo-linux-x86_64.tar.gz` — выложить готовый локальный архив.
- `.\scripts\publish-vps.ps1 -Force` — запустить сборку на GitHub Actions даже при наличии локальных незакоммиченных изменений.

## 2. Ручная сборка и установка

### Сборка архива для Linux

Запустите workflow **Demo Server (Linux)** в GitHub Actions (`.github/workflows/demo-server.yml`) — он соберёт `crablogic-server` и `ui/dist` на `ubuntu-latest` и выдаст артефакт `crablogic-demo-linux-x86_64.tar.gz`.

### Подготовка VPS (один раз)

1. В DNS-записях вашего технического домена направьте A-запись на IP сервера и откройте порты `80` и `443` (если включён `ufw`: `sudo ufw allow 80,443/tcp`).
2. *(Рекомендуется для 1 ГБ ОЗУ)* Если на VPS нет swap, добавьте 1 ГБ swap на всякий случай:
   ```bash
   sudo fallocate -l 1G /swapfile && sudo chmod 600 /swapfile && sudo mkswap /swapfile && sudo swapon /swapfile
   echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab
   ```

### Установка и обновление вручную

Скопируйте архив на сервер (`scp crablogic-demo-linux-x86_64.tar.gz user@vps:~/`), затем на VPS:

```bash
tar -xzf crablogic-demo-linux-x86_64.tar.gz deploy/install-ubuntu.sh ./deploy/install-ubuntu.sh 2>/dev/null || true
sudo bash deploy/install-ubuntu.sh ваш-технический-домен.example crablogic-demo-linux-x86_64.tar.gz
```

Повторный запуск этой же команды с новым архивом обновит бинарь, визитку и интерфейс без простоя настройки.

## 3. Проверка работы

```bash
systemctl status crablogic-demo caddy
journalctl -u crablogic-demo -n 50 --no-pager
curl -i http://127.0.0.1:8090/healthz
```

- Визитка: `https://ваш-технический-домен.example/`
- Интерактивное демо: `https://ваш-технический-домен.example/demo/`
