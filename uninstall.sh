#!/usr/bin/env bash
# Native source/release bootstrap; removal and ownership checks live in Rust.
set -euo pipefail
HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"

if [[ -n "${LUMI_NATIVE_RELEASE:-}" ]]; then
  if [[ "$LUMI_NATIVE_RELEASE" != /* || ! -f "$LUMI_NATIVE_RELEASE" || ! -x "$LUMI_NATIVE_RELEASE" ]]; then
    echo 'LUMI_NATIVE_RELEASE must name an executable native release using an absolute path.' >&2
    exit 1
  fi
  exec "$LUMI_NATIVE_RELEASE" uninstall "$@"
fi

if [[ -f "$HERE/bin/lumi" && -x "$HERE/bin/lumi" ]]; then
  exec "$HERE/bin/lumi" uninstall "$@"
fi
if command -v cargo >/dev/null 2>&1; then
  exec cargo run --release --locked --manifest-path "$HERE/Cargo.toml" -p lumi-app -- uninstall "$@"
fi

# An installed native application can remove itself after the source toolchain
# is gone. Inspect the header first so a legacy Python launcher is never used.
installed="${HOME}/.local/share/lumi/current/bin/lumi"
if [[ -f "$installed" && -x "$installed" ]]; then
  magic=''
  IFS= read -r -n 4 magic < "$installed" || true
  if [[ "$magic" == $'\x7fELF' ]] && help_output=$("$installed" --help); then
    case "$help_output" in
      *$'\n  uninstall '*) exec "$installed" uninstall "$@" ;;
    esac
  fi
fi
echo 'Use a native Lumi executable with uninstall support, set LUMI_NATIVE_RELEASE, or install Rust/Cargo for source uninstallation.' >&2
exit 1
