# Arch Linux official repository adoption

Research date: December 1, 2026. Target: an Arch-maintained package in `extra`,
installed through pacman. No AUR publication is planned. This document is a
preparation plan; Lumi has not been accepted or submitted to Arch.

A [working candidate](../packaging/arch/PKGBUILD) now builds from the pinned rc19
commit. Its [qualification record](reviews/ARCH_PACKAGE_2026-12-01.md) covers a
clean official-Arch bootstrap, package lifecycle tests and matching rebuilds.
Remaining device identities, fresh-credential early boot, final release
selection and Arch maintainer adoption remain pending. Deliberate hotplug recovery testing is
optional under the [current validation scope](HARDWARE_VALIDATION.md#current-scope);
older candidate instructions do not make it an acceptance gate.

The [native migration](reviews/ARCH_NATIVE_2026-12-02.md) is now validated on
the maintainer's CachyOS host with unchanged settings, user-confirmed output
and a fresh serial open under the package rules. Fresh-credential early boot
and remaining identities remain open. The [rc19 package-aware guard](reviews/PACKAGE_GUARD_2026-12-02.md) now protects the retained private installation.

## Admission route

Arch staff must take responsibility for the package. The
[Package Maintainer guidelines](https://wiki.archlinux.org/title/Package_Maintainer_guidelines#Rules_for_packages_entering_the_extra_repository)
normally require popularity, but exempt drivers and certain other categories.
Other additions need a proposal on aur-general and agreement from three other
Package Maintainers. Lumi is a userspace LCD driver/application, so asking a
maintainer whether the driver exception applies is a reasonable route, not an
established qualification. AUR publication is not stated as a universal
prerequisite. That mailing list's name does not mean publishing an AUR package.

We can prepare sources, packaging and evidence. An Arch maintainer controls
acceptance and official uploads; upstream cannot deploy directly into `extra`.
We should seek an existing maintainer interested in hardware utilities. Becoming
an Arch Package Maintainer ourselves is a separate community process, not a
prerequisite or a release shortcut.

## Proposed package design

Start with one desktop package, provisionally `lumi`, containing the existing CLI,
GUI, daemon and Face assets. Check name availability and coordinate with Arch
before fixing the name; the live package search was inaccessible during this
research, so absence or availability has not been established. A split CLI/GUI
package can follow demonstrated demand. Keep the architecture decision open
until the built archive is inspected; pure Python application code suggests
`any`, while dependency availability still limits supported platforms.

Use Arch's standard Python build path: `python -m build --wheel --no-isolation`,
then `python -m installer --destdir="$pkgdir" dist/*.whl`. Build dependencies
must already be supplied by the clean environment, without pip downloads during
build/check/package. See the
[Python packaging guidance](https://wiki.archlinux.org/title/Python_package_guidelines)
and the [source-selection RFC](https://rfc.archlinux.page/0020-sources-for-python-packaging/).
Prefer an immutable upstream release source archive with real checksums,
complete tests/assets and, when available, a verifiable source signature.

Proposed dependency mapping, to be checked in a clean official Arch environment:

| Use | Arch packages |
| --- | --- |
| Python runtime / required metadata | `python`, `python-pyserial`, `python-pillow`, `python-numpy` |
| Desktop and ordinary CPU metrics | `pyside6`, `python-psutil` |
| Video conversion / previews | `ffmpeg` |
| User service / device integration | `systemd` |
| Optional additional sensor provider | `lm_sensors` |
| Wheel build/install | `python-build`, `python-installer`, `python-setuptools`, `python-wheel` |
| Checks | `python-pytest`, `desktop-file-utils`; GUI dependencies above |

The package name for Qt bindings is
[`pyside6`](https://archlinux.org/packages/extra/x86_64/pyside6/), rather than
`python-pyside6`. Current official entries also confirm
[`python-pyserial`](https://archlinux.org/packages/extra/any/python-pyserial/),
[`python-pillow`](https://archlinux.org/packages/extra/x86_64/python-pillow/)
and [`python-numpy`](https://archlinux.org/packages/extra/x86_64/python-numpy/).
Do not pin the package to today's exact dependency versions. Validate current
system versions, including Pillow/NumPy/Qt, rather than reusing our pip constraints.
NVIDIA metrics should use an already installed compatible provider; avoid
pulling in a graphics driver merely to offer an optional metric.

The filesystem contract should be:

| Content | Package-owned location |
| --- | --- |
| Entry point | `/usr/bin/lumi` |
| Python module and existing packaged assets | System Python site-packages |
| Desktop entry | `/usr/share/applications/lumi.desktop`, launching `/usr/bin/lumi gui` |
| User service | `/usr/lib/systemd/user/lumi.service`, explicit `/usr/bin/lumi daemon` |
| Device rules | `/usr/lib/udev/rules.d/` |
| Notices / user documentation | `/usr/share/licenses/lumi/`, `/usr/share/doc/lumi/` |

These paths follow the
[Arch package guidelines](https://wiki.archlinux.org/title/Arch_package_guidelines).
Do not run `install.sh`, create private virtual environments, write into home
directories, invoke sudo, enable lingering or automatically start the daemon
inside package hooks. Preserve per-user settings and Faces outside package
ownership. The current installer remains a separate installation method.

## Lumi-specific work before a candidate is ready

- [x] Write a 0BSD-licensed candidate PKGBUILD with pinned source, actual
  checksums, declared dependencies and build/check/package functions.
- [ ] Retarget a qualified published release before the maintainer proposal;
  the current source is an immutable rc19 commit, not a new official release.
- [x] Supply a distribution desktop entry and service with absolute system
  paths. The current service assumes installer rewriting; the desktop entry
  currently comes from the per-user installer.
- [ ] Complete USB access review with the prospective packager. The candidate
  replaces legacy broad 0666 rules with known VID/PID-and-serial matches,
  0660/uaccess and an explicit uucp option for headless operation. Native
  migration retired the local legacy rule and verified active-session access
  plus fresh-process group access without a named-user ACL. Fresh-credential
  native early boot and remaining asleep/reset identities still need testing;
  the already running user manager has older group credentials. See
  [native qualification](reviews/ARCH_NATIVE_2026-12-02.md).
- [x] Audit complete GPL/OFL notices, font provenance and artwork provenance.
  All 12 fonts/notices match pinned upstream sources and all 21 procedural images
  regenerate exactly; see [devtools and provenance evidence](reviews/ARCH_DEVTOOLS_2026-12-02.md).
  The renderer currently expects bundled font files and checksums; replacing
  them with distro fonts requires a deliberate compatibility design. Include
  font licenses even if a later package splits font assets.
- [x] Validate managed migration from the per-user installation: its launcher can shadow
  `/usr/bin/lumi`, its desktop entry can shadow the system entry, and its user
  service can override the packaged unit. Back up settings, identify managed
  files, retain rollback, and test a controlled owner handoff. Never delete
  arbitrary user files or enable two competing device owners.
- [x] Document package-managed upgrades/removal: pacman owns application files;
  user data remains; restarting a running owner is an explicit user operation.
  Ensure cleanup/uninstall instructions distinguish installation methods.

## Build and acceptance checklist

- [x] Build in a clean official Arch environment (rootless bootstrap/chroot,
  with official core/extra only); record its dependency inventory.
- [x] Repeat with standard devtools `extra-x86_64-build`: official core/extra
  chroots, 581 passing tests and identical runtime payload. The prospective
  maintainer may repeat on their infrastructure; see
  [qualification](reviews/ARCH_DEVTOOLS_2026-12-02.md) and
  [clean chroot guidance](https://wiki.archlinux.org/title/DeveloperWiki:Building_in_a_clean_chroot).
- [x] Run `namcap` on the recipe and archive; resolve or explain findings.
- [x] Run the full offscreen suite against the staged wheel, then smoke-test
  the pacman-installed package;
  verify CLI help, no-device diagnostics, fonts, Faces and desktop entry.
  Tests must not require a panel or use the host's user configuration.
- [x] Audit archive paths, dependencies, license files, source checksums and
  accidental build paths. Compare independent rebuilds and investigate drift.
- [x] Test fresh install, pkgrel upgrade, removal/reinstall and user-file
  preservation in the disposable Arch environment.
- [x] Test migration from the private installation, active-session access and
  a new native-owner connection, with user-confirmed panel output.
- [ ] Qualify fresh-credential early boot and remaining identities. Keep these
  checks separate from package lifecycle qualification.
- [x] Guard package-managed CLI rollback against invoking the private installer, including inherited and unconfirmed system copies.
- [ ] Finish our existing soak, hardware evidence and hosted CI gates before
  calling a release broadly qualified. These are Lumi's project gates, not a
  claim that Arch mandates this specific soak or CI provider.
- [ ] Select the qualified release, publish its immutable sources, and assemble
  the maintainer proposal below. Restore hosted execution before another
  official Lumi preview publication under our existing release policy.
- [ ] Obtain an Arch maintainer's interest, confirm the admission route and name,
  address their review, then let Arch staff perform official inclusion.

## Maintainer proposal draft — not sent

> Lumi is a GPL-3.0-or-later userspace driver, CLI and Qt desktop application for
> revision C USB round LCD panels. This maintained fork adds reliable packaging,
> Face customization, diagnostics and regression coverage. We would like to
> prepare it for extra without an AUR publication. Would its hardware-driver role
> qualify for the driver popularity exception, and is an interested Arch package
> maintainer available? We can supply a reviewed PKGBUILD, immutable release
> sources, complete asset licenses, clean official-Arch build results and
> install/upgrade/migration evidence. Remaining hardware limitations will be
> stated explicitly. Source: https://github.com/sameer-b/lumi.

Do not send this draft as a ready-for-inclusion request until the promised
evidence exists. No external maintainer messages have been sent.

If inclusion is declined or nobody adopts the package, record that outcome.
Signed downloadable packages (`pacman -U`) or a project-hosted signed pacman
repository could provide an AUR-free interim channel, but neither is an Arch
official repository. They are fallback options, not the requested acceptance
result, and no repository hosting or signing identity is configured here.
