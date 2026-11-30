#!/usr/bin/env bash
# Stage and validate a new Lumi environment before switching the launcher.
# ./install.sh [--no-daemon] [--rollback]
set -e
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if ! command -v python3 >/dev/null 2>&1; then
  echo "Python 3.9 or newer is required, including venv support." >&2
  exit 1
fi
exec python3 "$HERE/src/lumi/installer.py" "$@"
