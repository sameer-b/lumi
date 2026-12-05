# Native Arch package qualification

The separate `packaging/arch/PKGBUILD.rust` builds the Rust rewrite as a
qualification candidate. It does not replace the stable recipe yet and has not
been accepted into an official Arch repository. No package was installed during
this check; the existing Lumi service, launcher, USB policy, and panel remained
untouched.

## Recorded build

- Source: `2b1fe314dc13e51b5120fd9d62f2e3bdadc3d431`, downloaded from the fork's
  commit-pinned codeload archive and verified against the recipe checksum.
- Command: `makepkg --nodeps --noconfirm`, in a new temporary build directory,
  with an existing Cargo cache/target directory. Dependencies were already
  available; this is not yet a clean-chroot or clean-OS qualification.
- Native default desktop executable and offline notice collector built with the
  lockfile. All 264 workspace tests passed (one separately exercised release
  staging test is normally ignored). Desktop entry validation and empty-profile
  native diagnostics passed. Community TLS qualification is not enabled in the
  release binary; the offline examples remain available.
- Package: `lumi-rust-0.3.0alpha1.g2b1fe31-1-x86_64.pkg.tar.zst`, 9,071,093 bytes.
  SHA-256: `8186854f5acf3fa843c6b984d7126b101f1faacb7f384928d61a253908236ebc`.
- Payload: native executable, embedded resources, systemd unit/USB policy,
  desktop entry, documentation, bundled-font licenses, and 295 component notice
  files plus their manifest. Inspection found no `.py`, `.pyc`, `.pyo`, venv,
  or `site-packages` payload.
- The extracted executable passed help, fonts, Face listing, and desktop/system
  diagnostics with `PATH` pointing to a nonexistent directory, a temporary HOME,
  and a working directory outside the checkout. No serial device was opened.

## Inspection findings

Static ELF scanning reports dynamically loaded display libraries and invoked
systemd tools as potentially unused. They remain runtime dependencies. `libgcc`
was selected using the actual installed owner of `libgcc_s.so.1`.

The host `licenses` database is version `20240728`; it lacks
`Ubuntu-font-1.0`, which is a valid identifier in the
[official SPDX list](https://spdx.org/licenses/Ubuntu-font-1.0.html). An isolated
read-only namespace with current official SPDX identifiers removes this stale
checker-data error. The host license database was not changed. Namcap still
reports the expected dynamic-library/tool and ELF-loader warnings; no unresolved
error remains with current SPDX data. Full notice text, including GUI font
licenses, is preserved in the package.

## Remaining release gates

Full feature/visual/media parity, broader codecs, physical panel playback and
recovery, installer OS activation and migration, clean-chroot/package install and
upgrade/rollback, final Python source removal, and release signing remain open.
The native package result proves an interpreter-free artifact can be built and
inspected; it does not justify production cutover yet.
