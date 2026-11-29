#!/usr/bin/env bash
# Lumi — one-command installer for end users (Linux).
#
# Installs into a persistent venv at ~/.local/share/lumi/venv and symlinks the
# `lumi` CLI onto ~/.local/bin. This means the project folder can live ANYWHERE
# during install and can be moved or deleted afterwards — the install is
# self-contained under your home directory.
#
#   ./install.sh              # full install + daemon prompt
#   ./install.sh --no-daemon  # skip the systemd daemon
set -e

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$HERE"

WITH_DAEMON=1
case "${1:-}" in
  "") ;;
  --no-daemon) WITH_DAEMON=0 ;;
  *) echo "Usage: $0 [--no-daemon]" >&2; exit 2 ;;
esac

# Fail before touching an existing installation or asking for elevated access.
if ! command -v python3 >/dev/null 2>&1; then
  echo "Python 3.9 or newer is required. Install Python and its venv support." >&2
  exit 1
fi
python3 "$HERE/src/lumi/diagnostics.py" --system-only
if ! python3 -c 'import venv, ensurepip' >/dev/null 2>&1; then
  echo "Python venv/ensurepip support is required (often packaged as python3-venv)." >&2
  exit 1
fi

VENV="$HOME/.local/share/lumi/venv"
BIN="$HOME/.local/bin"

# Keep the owner from importing a mixture of old and new modules during upgrade.
# Restore an already active user service on success or failure.
RESTORE_SERVICE=0
restore_service() {
  install_status=$?
  trap - EXIT
  if [[ "$RESTORE_SERVICE" -eq 1 ]]; then
    if ! systemctl --user start lumi.service; then
      echo "Lumi was installed, but its service could not restart. Check systemctl --user status lumi." >&2
      [[ "$install_status" -ne 0 ]] || install_status=1
    fi
  fi
  exit "$install_status"
}
trap restore_service EXIT
if command -v systemctl >/dev/null 2>&1 && systemctl --user is-active -q lumi.service; then
  RESTORE_SERVICE=1
  systemctl --user stop lumi.service
fi
CONTROL_SOCKET="${XDG_RUNTIME_DIR:-$HOME/.cache}/lumi/control.sock"
if [[ -S "$CONTROL_SOCKET" ]] && python3 - "$CONTROL_SOCKET" <<'PY'
import errno
import socket
import sys

with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
    connection.settimeout(1)
    try:
        result = connection.connect_ex(sys.argv[1])
    except OSError:
        result = errno.EACCES  # Fail closed when ownership cannot be checked.
sys.exit(1 if result in (errno.ENOENT, errno.ECONNREFUSED) else 0)
PY
then
  echo "A manually started Lumi service is running. Run 'lumi service stop', then retry installation." >&2
  exit 1
fi

echo "==> [1/4] Installing Lumi into a persistent venv ($VENV)..."
mkdir -p "$(dirname "$VENV")"
if [[ ! -d "$VENV" ]]; then
  python3 -m venv "$VENV"
fi
# shellcheck disable=SC1091
source "$VENV/bin/activate"
python -m pip install --quiet '.[gui,sensors]'   # GUI plus live CPU metrics
python -m lumi.diagnostics --desktop --no-device
deactivate

echo "==> [2/4] Putting 'lumi' on PATH (~/.local/bin)..."
mkdir -p "$BIN"
ln -sf "$VENV/bin/lumi" "$BIN/lumi"
echo "    Installed: $(readlink "$BIN/lumi")"
if [[ ":$PATH:" != *":$BIN:"* ]]; then
  echo "    NOTE: ~/.local/bin is not in your PATH. Add it to your shell rc."
fi

echo "==> [3/4] Installing udev rule (serial access without root)..."
if ! cmp -s "$HERE/99-lumi.rules" /etc/udev/rules.d/99-lumi.rules; then
  sudo cp "$HERE/99-lumi.rules" /etc/udev/rules.d/
  sudo udevadm control --reload-rules
  sudo udevadm trigger
  echo "    Installed. Unplug/replug the panel (or reboot) if it's already connected."
else
  echo "    Already installed."
fi

if [[ "$WITH_DAEMON" -eq 1 ]]; then
  echo "==> [4/4] Setting up autostart + shutdown-TURNOFF daemon..."
  read -r -p "    Enable the systemd user daemon (autostart at boot, TURNOFF at shutdown)? [y/N] " ans
  if [[ "$ans" =~ ^[Yy]$ ]]; then
    mkdir -p "$HOME/.config/systemd/user"
    sed -e "s|ExecStart=.*|ExecStart=$BIN/lumi daemon|" \
        "$HERE/lumi.service" > "$HOME/.config/systemd/user/lumi.service"
    systemctl --user daemon-reload
    systemctl --user enable lumi.service
    if ! loginctl show-user "$USER" 2>/dev/null | grep -q '^Linger=yes'; then
      echo "    Enabling linger (so the service runs at boot) — needs sudo:"
      sudo loginctl enable-linger "$USER"
    fi
    systemctl --user restart lumi.service || true
    echo "    Daemon enabled. Logs: journalctl --user -u lumi -f"
  else
    echo "    Skipped. You can run 'lumi daemon' manually anytime."
  fi
fi

echo
echo "Done. The project folder can now be moved or deleted."
echo "Try:"
echo "  lumi info        # detect the panel"
echo "  lumi ls video    # list stored videos"
echo "  lumi gui         # open the UI"
echo "  lumi --help"
