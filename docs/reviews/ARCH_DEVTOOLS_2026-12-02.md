# Standard Arch devtools and asset qualification — December 2, 2026

This closes the standard clean-chroot build and technical asset-provenance
checks for the local rc19 candidate. It does not establish Arch acceptance,
remaining hardware compatibility, fresh-credential native early boot or hosted CI.
The maintainer again confirmed correct video and overlays from the native pacman
installation. No owner restart or display handoff was needed for this pass.

## Standard build

Installed devtools `1:1.5.3-1` and namcap `3.6.0-3` on the CachyOS host:
28 new packages, **no existing package upgrades or removals**, verified against
before/after pacman inventories. Ran the unmodified candidate recipe through:

```sh
SOURCE_DATE_EPOCH=1796236470 extra-x86_64-build -r /home/sam/.cache/lumi-archbuild
```

Devtools created its standard root and working chroots with the official
`extra.conf`, official `core`/`extra` repositories and systemd-nspawn. This is
separate from the earlier rootless bootstrap. The `.BUILDINFO` records
`buildtool = devtools`, version `1:1.5.3-1-any`, `/build`, `/startdir` and the
complete dependency inventory. No CachyOS repositories or pip downloads were
used inside the build. The prospective Arch maintainer may still repeat this
on their own infrastructure.

- Source: immutable `e8d047c46829c053281e7e4d2f61b5b06e576f96`.
- Source SHA256: `b4336789fcada33ea045eb4492b557b22a791de4608d13b289e0527fda629efd`.
- PKGBUILD SHA256: `548a672209036e83d7c8b2a6c65e901c3b12896c242cc21fd18405d3cc1bffc0`.
- Result: `lumi-0.2.0rc19-1-any.pkg.tar.zst`, exit **0**.
- Archive SHA256: `f8839564ab2243c41d55921c135006d56de8836e0fc557ac1ac8fad47a0e5f40`.
- Tests: **581 passed, 1 expected skip**, 33.36 seconds, against the staged
  wheel. The optional real private-installer smoke already passed separately
  in [rc19 qualification](PACKAGE_GUARD_2026-12-02.md).
- CLI help, desktop/no-device diagnostics and desktop-entry validation passed.
- Namcap: no recipe errors; five explained archive warnings. Three mistake
  imported sibling-module attributes for missing modules (`system_checks`,
  `report`, `installation_context`); ffmpeg and systemd are used through subprocesses.
  It also reports the pacman database's `%INSTALLED_DB%` key as unknown.
- `checkpkg` skipped comparison because Lumi is absent from the configured
  repositories; no official package comparison is claimed.

During initial bootstrap, the host's initcpio transaction hook tried to execute
its absent helper inside the new chroot. Pacstrap continued, locale setup
completed, then the normal dependency/build/check/package/namcap stages passed.
No host kernel was installed or changed. Retain this bootstrap warning in the
receipt rather than describing the entire log as warning-free.

The new archive's **252 non-directory payload files** exactly match the installed
candidate (`39609d7ac9da167ace575fc4eeeb10798f19b8d1e6e4d8570075075ba0a6abfa`).
Only `.BUILDINFO`, `.MTREE` and `.PKGINFO` were excluded from this comparison.
Different build metadata means these two complete archives are not byte-identical;
the earlier matching-build claim applies to the recorded bootstrap environment.
There was no reason to reinstall identical runtime files. Pacman still reports
**283 files, zero altered**, with the same active owner PID 112589. Its read-only
performance snapshot recorded zero stage failures during this pass.

## Asset provenance

The [machine-readable receipt](ARCH_ASSET_PROVENANCE_2026-12-02.json) records
immutable sources, hashes and each comparison result.

- All **12 bundled font binaries** match their catalog byte count and SHA256,
  and match downloads from Google Fonts revision
  `3be84ecb1cb6f259e6766badc72d86fcb28f5232` byte-for-byte.
- All **12 complete OFL notices**, including copyright notices, match the
  sibling upstream `OFL.txt` exactly. The audit checks the license's termination
  and disclaimer sections as well as its title. These are unmodified fonts;
  catalog display labels do not replace the full notices. The
  [official OFL text](https://openfontlicense.org/open-font-license-official-text/)
  permits bundling with software while retaining the required notices and license.
- The three repository generators (`build_glass_themes.py`,
  `build_rgb_themes.py`, `build_collection_themes.py`) independently regenerated
  all **21 artwork PNGs** in a separate directory: exact bytes and RGBA pixels
  match, and every content-addressed filename matches its SHA256.
- Every artwork file is referenced by a bundled Face. Image-asset declarations
  retain Lumi contributor attribution, GPL-3.0-or-later licensing and generator
  notices. The Glass images are procedural Lumi artwork, with no imported Apple
  artwork. This audit covers shipped assets, not future community submissions.
- The package includes the full application GPL text and all 12 OFL notices in
  `/usr/share/licenses/lumi/`, in addition to runtime font notices. Packaging's
  0BSD license does not relicense the application or fonts.

Private raw evidence is retained under
`~/.local/state/lumi/validation/20261202-devtools/`: complete build logs, recipe
and package namcap logs, `.BUILDINFO`, source/archive hashes, asset audit script
and results, regenerated images, host package delta and native performance
snapshot. This is a technical source/notices audit; Arch's own packaging review
remains external.
