#!/usr/bin/env bash
# Установка или обновление визитки и веб-демо CrabLogic на Ubuntu (1 ГБ ОЗУ, 10 ГБ диск).
# Использование:
#   sudo ./install-ubuntu.sh <домен> [путь/к/crablogic-demo-linux-x86_64.tar.gz]
set -euo pipefail

if [[ "${EUID:-$(id -u)}" -ne 0 ]]; then
  echo "Запустите от root (sudo)." >&2
  exit 1
fi

DOMAIN="${1:-}"
ARCHIVE="${2:-}"
INSTALL_DIR="/opt/crablogic-demo"
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"

if [[ -z "$DOMAIN" ]]; then
  echo "Использование: sudo $0 <домен> [crablogic-demo-linux-x86_64.tar.gz]" >&2
  exit 1
fi

echo "==> Проверка пользователя crablogic и каталога $INSTALL_DIR"
if ! id -u crablogic >/dev/null 2>&1; then
  useradd --system --home-dir "$INSTALL_DIR" --shell /usr/sbin/nologin crablogic
fi
mkdir -p "$INSTALL_DIR"

if [[ -n "$ARCHIVE" ]]; then
  if [[ ! -f "$ARCHIVE" ]]; then
    echo "Архив не найден: $ARCHIVE" >&2
    exit 1
  fi
  echo "==> Распаковка $ARCHIVE в $INSTALL_DIR"
  TMP_DIR="$(mktemp -d)"
  trap 'rm -rf "$TMP_DIR"' EXIT
  tar -xzf "$ARCHIVE" -C "$TMP_DIR"
  rm -f "$INSTALL_DIR/crablogic-server"
  rm -rf "$INSTALL_DIR/docs" "$INSTALL_DIR/ui" "$INSTALL_DIR/library" "$INSTALL_DIR/examples"
  cp -a "$TMP_DIR"/. "$INSTALL_DIR"/
fi

if [[ ! -x "$INSTALL_DIR/crablogic-server" ]]; then
  echo "Не найден исполняемый файл $INSTALL_DIR/crablogic-server. Передайте архив вторым аргументом." >&2
  exit 1
fi
chown -R crablogic:crablogic "$INSTALL_DIR"

echo "==> Установка Caddy (если ещё не установлен)"
if ! command -v caddy >/dev/null 2>&1; then
  apt-get update -qq
  apt-get install -y -qq debian-keyring debian-archive-keyring apt-transport-https curl gnupg
  curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/gpg.key' | gpg --dearmor -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg
  curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt' | tee /etc/apt/sources.list.d/caddy-stable.list >/dev/null
  apt-get update -qq
  apt-get install -y -qq caddy
fi

echo "==> Установка systemd-юнита crablogic-demo"
SERVICE_SRC="$INSTALL_DIR/deploy/crablogic-demo.service"
[[ -f "$SERVICE_SRC" ]] || SERVICE_SRC="$SCRIPT_DIR/crablogic-demo.service"
cp "$SERVICE_SRC" /etc/systemd/system/crablogic-demo.service
systemctl daemon-reload
systemctl enable crablogic-demo
systemctl restart crablogic-demo

echo "==> Настройка Caddyfile для домена $DOMAIN"
CADDY_SRC="$INSTALL_DIR/deploy/Caddyfile"
[[ -f "$CADDY_SRC" ]] || CADDY_SRC="$SCRIPT_DIR/Caddyfile"
sed "s|demo\.example\.com|${DOMAIN}|g" "$CADDY_SRC" > /etc/caddy/Caddyfile
caddy validate --config /etc/caddy/Caddyfile
systemctl enable caddy
systemctl reload-or-restart caddy

echo "==> Проверка локального healthz"
ok=0
for _ in $(seq 1 10); do
  if curl -fsS http://127.0.0.1:8090/healthz; then
    ok=1
    break
  fi
  sleep 1
done
if [[ "$ok" -ne 1 ]]; then
  echo "Сервер не ответил на http://127.0.0.1:8090/healthz" >&2
  exit 1
fi
echo ""
echo "Готово! Сайт: https://${DOMAIN}/   Демо: https://${DOMAIN}/demo/"
