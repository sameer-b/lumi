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

## Alpha 2 refresh

- Source: `e8a164d099552302823bdff966c2c4f2f7ac9541`, checksum-pinned
  codeload archive, built in a fresh temporary directory with the existing
  Cargo cache/target. This remains a host build, not a clean-chroot check.
- `makepkg --nodeps --noconfirm` passed, including all 295 workspace tests,
  desktop entry validation and empty-profile diagnostics. The build includes
  bounded Matroska AVC, animated media previews, native file pickers and the
  patched ZIP dependency. Later GIF disposal fixes are not in this package.
- Package: `lumi-rust-0.3.0alpha2.ge8a164d-1-x86_64.pkg.tar.zst`,
  9,387,397 bytes, SHA-256
  `27278be34528ca81d22f5efd741ee1f1f1162c18913a3bf62e1a4edeaa7bcbf9`.
- Extracted payload: no Python source/bytecode, venv or site-packages;
  298 dependency notice/manifest files. Help and desktop/system diagnostics
  passed with a new HOME and a nonexistent PATH, without opening the panel.
- The new chooser dynamically loads system D-Bus and uses the desktop portal.
  Both runtime dependencies are declared; desktop-specific portal backend
  guidance is included. Host namcap still reports the previously documented
  stale Ubuntu-font-1.0 SPDX error and dynamic-library/tool warnings. This
  refresh did not re-run the current-SPDX namespace workaround.
- No package was installed; the stable application remains the production owner.

## Host inspection findings

## Alpha 3 refresh

- Source: `24a4de22ffa9c005c1113a2cea7d9ace9792d4d6`, pinned archive with
  verified checksum. A fresh host build passed all 317 workspace tests,
  desktop entry validation and empty-profile diagnostics. This includes
  corrected renderer compositing/corners, bounded GIF disposal/color handling,
  VP8 IVF/WebM/Matroska, and the shared CFR selector.
- Package: `lumi-rust-0.3.0alpha3.g24a4de2-1-x86_64.pkg.tar.zst`,
  9,493,163 bytes, SHA-256
  `c87074c17e444ec5bef31e2f62ac53896c2c20dd84cb89ecb5d4c0c9a6408279`.
- Extracted payload has no Python source/bytecode, venv or site-packages;
  299 dependency notice/manifest files include the VP8 decoder's BSD notice.
  Help and desktop/system diagnostics pass with a new HOME and nonexistent
  PATH. The package was not installed and opened no serial device.
- Clean-chroot/install/upgrade and physical qualification remain open. The
  previously recorded host namcap/SPDX-data limitation was not requalified in
  this refresh. Community HTTPS is still default-off in this pinned candidate.

## Host checker findings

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
