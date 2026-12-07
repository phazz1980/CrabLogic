#!/usr/bin/env bash
set -euo pipefail

# Idempotent installer for standalone CrabLogic Telegram bot on Ubuntu/Debian VPS.
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/phazz1980/CrabLogic/main/scripts/telegram-bot/install-vps.sh | bash
# Or locally:
#   INSTALL_DIR=/opt/crablogic-bot BOT_USER=ubuntu bash install-vps.sh

INSTALL_DIR="${INSTALL_DIR:-/opt/crablogic-bot}"
if [[ -z "${BOT_USER:-}" ]]; then
  if [[ "$(id -u)" -eq 0 ]]; then
    BOT_USER="crabbot"
  else
    BOT_USER="$(id -un)"
  fi
fi

CODE_REPO="${CODE_REPO:-https://github.com/phazz1980/CrabLogic.git}"
CODE_REF="${CODE_REF:-main}"
SERVICE_NAME="${SERVICE_NAME:-crablogic-tg-bot}"
API_PORT="${API_PORT:-8765}"

SUDO=""
if [[ "$(id -u)" -ne 0 ]]; then
  SUDO="sudo"
fi

run_as_bot() {
  if [[ "$(id -un)" == "$BOT_USER" ]]; then
    bash -c "$1"
  elif [[ "$(id -u)" -eq 0 ]]; then
    su -s /bin/bash "$BOT_USER" -c "$1"
  else
    sudo -u "$BOT_USER" bash -c "$1"
  fi
}

echo "==> Installing system dependencies (git, python3, python3-venv)..."
if ! command -v git >/dev/null 2>&1 || ! python3 -m venv --help >/dev/null 2>&1; then
  $SUDO apt-get update -y
  $SUDO apt-get install -y git python3 python3-venv
fi

if [[ "$(id -u)" -eq 0 ]] && ! id "$BOT_USER" >/dev/null 2>&1; then
  echo "==> Creating system user $BOT_USER..."
  useradd --system --create-home --shell /bin/bash "$BOT_USER"
fi

echo "==> Preparing $INSTALL_DIR for $BOT_USER..."
$SUDO mkdir -p "$INSTALL_DIR/data"
$SUDO chown -R "$BOT_USER:$BOT_USER" "$INSTALL_DIR"

CODE_DIR="$INSTALL_DIR/CrabLogic"
BOT_DIR="$CODE_DIR/scripts/telegram-bot"
DATA_DIR="$INSTALL_DIR/data"

echo "==> Fetching CrabLogic bot code ($CODE_REF)..."
if ! $SUDO test -d "$CODE_DIR/.git"; then
  run_as_bot "git clone --filter=blob:none --sparse --branch '$CODE_REF' '$CODE_REPO' '$CODE_DIR'"
  run_as_bot "git -C '$CODE_DIR' sparse-checkout set scripts/telegram-bot"
else
  run_as_bot "git -C '$CODE_DIR' pull --ff-only"
fi

echo "==> Setting up Python virtualenv..."
if ! $SUDO test -d "$INSTALL_DIR/.venv"; then
  run_as_bot "python3 -m venv '$INSTALL_DIR/.venv'"
fi
run_as_bot "'$INSTALL_DIR/.venv/bin/pip' install --upgrade pip -q"
run_as_bot "'$INSTALL_DIR/.venv/bin/pip' install -r '$BOT_DIR/requirements.txt' -q"

ENV_FILE="$BOT_DIR/.env"
if ! $SUDO test -f "$ENV_FILE"; then
  echo "==> Creating $ENV_FILE from .env.example..."
  API_TOKEN="$(python3 -c 'import secrets; print(secrets.token_hex(24))')"
  run_as_bot "cp '$BOT_DIR/.env.example' '$ENV_FILE'"
  run_as_bot "sed -i 's|^DATA_DIR=.*|DATA_DIR=$DATA_DIR|' '$ENV_FILE'"
  run_as_bot "sed -i 's|^WRITE_AUTHORS=.*|WRITE_AUTHORS=1|' '$ENV_FILE'"
  run_as_bot "sed -i 's|^COLLECT_ALL=.*|COLLECT_ALL=1|' '$ENV_FILE'"
  run_as_bot "sed -i 's|^API_TOKEN=.*|API_TOKEN=$API_TOKEN|' '$ENV_FILE'"
  run_as_bot "sed -i 's|^API_HOST=.*|API_HOST=0.0.0.0|' '$ENV_FILE'"
  run_as_bot "sed -i 's|^API_PORT=.*|API_PORT=$API_PORT|' '$ENV_FILE'"
  run_as_bot "chmod 600 '$ENV_FILE'"
fi

CURRENT_TOKEN="$($SUDO awk -F= '/^TELEGRAM_BOT_TOKEN=/{print $2; exit}' "$ENV_FILE")"
if [[ -z "$CURRENT_TOKEN" || "$CURRENT_TOKEN" == "123456:ABC..." ]]; then
  if [[ -z "${TELEGRAM_BOT_TOKEN:-}" ]] && [[ -t 0 ]]; then
    echo ""
    read -r -p "TELEGRAM_BOT_TOKEN (Enter to configure later): " TELEGRAM_BOT_TOKEN || true
    if [[ -n "${TELEGRAM_BOT_TOKEN:-}" ]]; then
      read -r -p "ALLOWED_CHAT_IDS (comma-separated, Enter to skip): " ALLOWED_CHAT_IDS || true
      read -r -p "ADMIN_USER_IDS (comma-separated, Enter to skip): " ADMIN_USER_IDS || true
    fi
  fi
  if [[ -n "${TELEGRAM_BOT_TOKEN:-}" ]]; then
    $SUDO python3 - "$ENV_FILE" "$TELEGRAM_BOT_TOKEN" "${ALLOWED_CHAT_IDS:-}" "${ADMIN_USER_IDS:-}" <<'PY'
import sys
from pathlib import Path

env_path = Path(sys.argv[1])
updates = {"TELEGRAM_BOT_TOKEN": sys.argv[2]}
if sys.argv[3]:
    updates["ALLOWED_CHAT_IDS"] = sys.argv[3]
if sys.argv[4]:
    updates["ADMIN_USER_IDS"] = sys.argv[4]

lines = env_path.read_text(encoding="utf-8").splitlines()
seen = set()
out = []
for line in lines:
    if "=" in line and not line.lstrip().startswith("#"):
        k, _ = line.split("=", 1)
        if k in updates:
            out.append(f"{k}={updates[k]}")
            seen.add(k)
            continue
    out.append(line)
for k, v in updates.items():
    if k not in seen:
        out.append(f"{k}={v}")
env_path.write_text("\n".join(out) + "\n", encoding="utf-8")
PY
    $SUDO chown "$BOT_USER:$BOT_USER" "$ENV_FILE"
    $SUDO chmod 600 "$ENV_FILE"
    CURRENT_TOKEN="$TELEGRAM_BOT_TOKEN"
  fi
fi

echo "==> Installing systemd unit /etc/systemd/system/${SERVICE_NAME}.service..."
TMP_UNIT="$(mktemp)"
sed -e "s|User=crabbot|User=$BOT_USER|g" \
    -e "s|/opt/crablogic-bot|$INSTALL_DIR|g" \
    "$BOT_DIR/crablogic-tg-bot.service" > "$TMP_UNIT"
$SUDO install -m 644 "$TMP_UNIT" "/etc/systemd/system/${SERVICE_NAME}.service"
rm -f "$TMP_UNIT"
$SUDO systemctl daemon-reload

echo ""
echo "Setup complete!"
echo "Data directory (messages.db, bugs.md, wishes.md, state.json): $DATA_DIR"
echo "Config file: $ENV_FILE"

if [[ -n "$CURRENT_TOKEN" && "$CURRENT_TOKEN" != "123456:ABC..." ]]; then
  echo "==> Starting $SERVICE_NAME..."
  $SUDO systemctl enable --now "$SERVICE_NAME"
  sleep 2
  if $SUDO systemctl is-active --quiet "$SERVICE_NAME"; then
    echo "Service $SERVICE_NAME is running."
  else
    echo "WARNING: $SERVICE_NAME is not active. Check: journalctl -u $SERVICE_NAME -n 50 --no-pager"
  fi
  if command -v curl >/dev/null 2>&1; then
    curl -fsS "http://127.0.0.1:${API_PORT}/health" && echo "" || echo "Health check pending..."
  fi
  API_TOKEN_VAL="$($SUDO awk -F= '/^API_TOKEN=/{print $2; exit}' "$ENV_FILE")"
  echo "API_TOKEN: $API_TOKEN_VAL"
  echo "Logs: journalctl -u $SERVICE_NAME -f"
else
  echo ""
  echo "Next steps:"
  echo "  1. In @BotFather, ensure /setprivacy -> Disable is set so the bot sees all group messages."
  echo "  2. Edit $ENV_FILE and set TELEGRAM_BOT_TOKEN (and optionally ALLOWED_CHAT_IDS, ADMIN_USER_IDS)."
  echo "  3. If you previously used GitHub Actions in CrabLogic-inbox, disable that workflow"
  echo "     (Actions -> Telegram inbox -> Disable workflow) so two instances do not share one token."
  echo "  4. For security, restrict port $API_PORT via firewall or put Caddy/nginx HTTPS in front of 127.0.0.1:$API_PORT"
  echo "     (and set API_HOST=127.0.0.1 in $ENV_FILE)."
  echo "  5. Start the service:"
  echo "       sudo systemctl enable --now $SERVICE_NAME"
  echo "  6. Check logs:"
  echo "       journalctl -u $SERVICE_NAME -f"
fi
