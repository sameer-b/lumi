# Local interpreter matrix qualification — December 2, 2026

Actual Python **3.9.25 core** and **3.11.18 desktop** profiles now pass against
the audited rc19 artifacts. This supplements the earlier Python 3.14 Arch/private
checks and minimum-version syntax audit. It does not restore hosted execution or
establish a clean Ubuntu desktop installation.

## Environment and isolation

Installed uv `0.13.12` in a private tools environment and used it to obtain
CPython 3.9.25 and 3.11.18 under `~/.cache/lumi-compat-python/`. No system Python,
pacman package, Lumi service, launcher or active installation changed. Host is
CachyOS x86_64; these are standalone CPython builds, not the workflow's Ubuntu
24.04 runners. Dependencies were resolved fresh into separate virtual
environments with separate HOME/XDG configuration, cache/data/runtime directories.

Installed the same universal rc19 wheel used by
[guard qualification](PACKAGE_GUARD_2026-12-02.md), then ran the source archive's
tests outside the checkout. Explicit module-origin assertions prove that imports
come from each installed wheel. Core explicitly has neither PySide6 nor psutil;
desktop imports both. Tests use offscreen Qt, no physical panel and no production
user settings or control socket.

- Wheel SHA256: `ad80ffcfe1bc822c398f2d0fd5bba1d95e655d3f3a3f75544dc2da4301bc629b`.
- Source SHA256: `32be030e732d3e55775be2ed71850e2e5c4948b213e492119fbad8285cf63f4d`.
- [Machine-readable receipt](PYTHON_MATRIX_2026-12-02.json): dependency inventories,
  interpreter versions, step exit codes, durations and matching runtime counts.

## Results

| Profile | Suite | Selected runtime dependencies | Build comparison |
| --- | --- | --- | --- |
| Python 3.9.25 core | **524 passed, 58 expected skips**, 31.57 s | Pillow 11.3.0, NumPy 2.0.2, pyserial 3.5, pytest 8.4.2 | All 113 runtime files match audited wheel |
| Python 3.11.18 desktop | **581 passed, 1 expected skip**, 32.81 s | Pillow 13.0.0, NumPy 2.4.6, PySide6 6.12.1, psutil 7.2.2, pytest 9.2.0 | All 113 runtime files match audited wheel |

Core skips cover 57 Qt-dependent checks (including the font picker) and
the explicit private-installer smoke. Desktop skips only that separately
opt-in installer smoke. The real private staged installation/rollback test
already passed on Python 3.14 in rc19 qualification; no unrun smoke is relabeled
as passing here. Python 3.9 emitted 47 Pillow deprecation warnings at the explicit
RGBA `Image.fromarray` mode argument; the current Pillow 13 desktop suite passes.
No warning-free or universal future-compatibility claim is made.

Both profiles also passed `pip check`, CLI help, no-device diagnostics, the
documented direct `diagnostics.py --system-only` invocation, and full source/
wheel rebuilds. Rebuilt runtime payloads exactly match the installed artifact;
whole archive byte reproducibility across interpreters is not claimed.

Python 3.11 additionally passed pinned Ruff 0.17.6, Bandit 1.9.4 medium/high
checks, Python 3.9 AST parsing, installer shell syntax and the release artifact
content/license/version audit against its rebuilt wheel/source pair. Bandit
retained two informational unused-B608-suppression warnings in GUI code; there
were no medium/high findings. Release audit outputs are local qualification
receipts; no tag or release was published.

## Harness correction and limits

The first harness added `-I` to the direct source diagnostics command. Isolated
mode removes the script directory from Python's import path, so its intentional
sibling `package_install` import failed on both interpreters. The documented
and CI command is `python src/lumi/diagnostics.py --system-only`, without `-I`.
That command passed on both profiles. Initial logs/results are retained alongside
the corrected command; all installed-module tests remain isolated with `-I`.
There was no runtime-source change and no test-suite rerun after this harness
correction; only the failed command and remaining build steps were executed.

Raw logs, inventories, module origins, isolated settings, initial/corrected
harness receipts and build artifacts remain under
`~/.local/state/lumi/validation/20261202-python-matrix/`. Hosted Python checks,
physical cold power-on, native fresh-credential early boot, remaining device
identities and Arch maintainer adoption remain separate open gates.
