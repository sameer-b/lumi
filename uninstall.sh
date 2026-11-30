#!/usr/bin/env bash
# Lumi — uninstaller (Linux). Reverses install.sh.
#
# Removes: the systemd user service, the persistent venv, the `lumi` symlink,
# and (with --purge) your settings/last-media state. The udev rule and linger
# require sudo and are removed with confirmation.
#
#   ./uninstall.sh           # remove app; keep your settings
#   ./uninstall.sh --purge   # also remove ~/.config/lumi + ~/.local/share/lumi
set -e

INSTALL_ROOT="$HOME/.local/share/lumi"
VENV="$INSTALL_ROOT/current"
[[ -x "$VENV/bin/lumi" ]] || VENV="$INSTALL_ROOT/venv"
BIN="$HOME/.local/bin/lumi"
UNIT="$HOME/.config/systemd/user/lumi.service"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
[[ "$DATA_HOME" = /* ]] || DATA_HOME="$HOME/.local/share"
DESKTOP_ENTRY="$DATA_HOME/applications/lumi.desktop"
PURGE=0
[[ "${1:-}" == "--purge" ]] && PURGE=1

if [[ -d "$INSTALL_ROOT" ]]; then
  if ! command -v flock >/dev/null 2>&1; then
    echo "Uninstall needs flock (from util-linux) to protect concurrent installs." >&2
    exit 1
  fi
  exec 9>"$INSTALL_ROOT/install.lock"
  if ! flock -n 9; then
    echo "Another Lumi install/rollback is running; retry uninstall after it finishes." >&2
    exit 1
  fi
fi

echo "==> Stopping + removing the systemd user service..."
if systemctl --user is-active -q lumi; then
  systemctl --user stop lumi
fi
CONTROL_SOCKET="${XDG_RUNTIME_DIR:-$HOME/.cache}/lumi/control.sock"
if [[ -S "$CONTROL_SOCKET" ]]; then
  # Wait for a manually started owner to release hardware before deleting its
  # interpreter or media. An unsuccessful stop aborts rather than removing files.
  "$VENV/bin/lumi" service stop
fi
systemctl --user disable lumi 2>/dev/null || true
rm -f "$UNIT"
systemctl --user daemon-reload

echo "==> Removing Lumi launchers and installed environments..."
if [[ -f "$DESKTOP_ENTRY" && ! -L "$DESKTOP_ENTRY" ]] && grep -qx 'X-Lumi-Managed=true' "$DESKTOP_ENTRY"; then
  rm -f "$DESKTOP_ENTRY"
fi
if [[ -L "$BIN" ]]; then
  case "$(readlink -m "$BIN")" in
    "$INSTALL_ROOT/"*) rm -f "$BIN" ;;
    *) echo "Keeping launcher that points outside this Lumi installation: $BIN" ;;
  esac
fi
rm -f "$INSTALL_ROOT/current" "$INSTALL_ROOT/previous" "$INSTALL_ROOT/activation.json"
rm -rf "$INSTALL_ROOT/versions" "$INSTALL_ROOT/venv"

echo "==> Removing the udev rule (sudo)..."
if [[ -f /etc/udev/rules.d/99-lumi.rules ]]; then
  sudo rm -f /etc/udev/rules.d/99-lumi.rules
  sudo udevadm control --reload-rules
  echo "    Removed. The panel will revert to root-only serial access."
fi

if [[ "$PURGE" -eq 1 ]]; then
  echo "==> Purging settings + media cache (~/.config/lumi, ~/.local/share/lumi)..."
  rm -rf "$HOME/.config/lumi" "$HOME/.local/share/lumi"
else
  echo "==> Keeping your settings (~/.config/lumi). Reinstall to resume where you left off."
  echo "    To wipe them too: ./uninstall.sh --purge"
fi

# Linger is harmless to leave enabled, but offer to clear it.
if loginctl show-user "$USER" 2>/dev/null | grep -q '^Linger=yes'; then
  read -r -p "Disable user linger (was enabled for boot autostart)? [y/N] " ans
  if [[ "$ans" =~ ^[Yy]$ ]]; then
    sudo loginctl disable-linger "$USER"
  fi
fi

echo
echo "Lumi uninstalled."
