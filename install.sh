#!/usr/bin/env bash
# Native bootstrap; installation and rollback live in Rust.
set -euo pipefail
HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"

daemon_args=(--daemon)
for argument in "$@"; do
  case "$argument" in
    --no-daemon|--daemon|--rollback) daemon_args=() ;;
  esac
done

if [[ -n "${LUMI_NATIVE_RELEASE:-}" ]]; then
  if [[ "$LUMI_NATIVE_RELEASE" != /* || ! -f "$LUMI_NATIVE_RELEASE" || ! -x "$LUMI_NATIVE_RELEASE" ]]; then
    echo 'LUMI_NATIVE_RELEASE must name an executable native release using an absolute path.' >&2
    exit 1
  fi
  exec "$LUMI_NATIVE_RELEASE" install "${daemon_args[@]}" "$@"
fi

if [[ -f "$HERE/bin/lumi" && -x "$HERE/bin/lumi" ]]; then
  exec "$HERE/bin/lumi" install "${daemon_args[@]}" "$@"
fi

if ! command -v cargo >/dev/null 2>&1; then
  echo 'Source installation requires Rust/Cargo. Alternatively set LUMI_NATIVE_RELEASE to a verified native executable.' >&2
  exit 1
fi
exec cargo run --release --locked --manifest-path "$HERE/Cargo.toml" -p lumi-app -- install "${daemon_args[@]}" "$@"
