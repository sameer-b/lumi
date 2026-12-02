# Arch package candidate qualification — December 1, 2026

## Candidate and isolation

`packaging/arch/PKGBUILD` builds `lumi-0.2.0rc18-1-any.pkg.tar.zst` from immutable
application commit `c7ce5e0fa8152179ebcb17347f2b4df9b53382da`. The downloaded source
SHA-256 is `6d3089c39b59d146c470502173ded8dccba361ea1d9e5be114302418c8f451ec`.
Desktop/service/rules/install guidance are local checksummed inputs. Packaging
files have a separate 0BSD license; application/font licensing is unchanged.

The environment was a newly extracted official Arch December 1 bootstrap,
verified with the installed keyring using `gpgv`: good signature from Pierre
Schmitz, signing key `3E80CA1A8B89F69CBA57D98A76A5EF9054449A5C`. Only official
core/extra repositories were configured. Declared build/check/runtime packages
were provisioned there. The inventory is retained with the lifecycle log.

The bootstrap ran in user, mount and PID namespaces with a private proc/dev
layout. Only null/zero/full/random/urandom/tty device nodes were bound; no LCD,
USB bus, host runtime sockets or home directory were mounted inside the chroot.
The build ran as an ordinary builder, not root. Pacman operated only in this
disposable environment. No host packages, installed Lumi files, USB rules or
device state were changed. Later lifecycle runs used a cleared environment.
This is an official-Arch dependency qualification, not a claim that devtools
itself was used. Repeating the receiving maintainer's devtools build remains open.

Bootstrap setup needed a chroot root mount for pacman's space check and a valid
private machine ID for D-Bus/Qt. The initial test run also exposed a missing
DejaVu fixture font; `ttf-dejavu` is now declared in checkdepends. These were
isolated environment/check dependency corrections, not application workarounds.

## Results

- **559 passed, one skip** against the staged built wheel with official Python
  3.14, Pillow 13, NumPy 2.5 and PySide6 6.12. The skip is the optional pip/venv
  private-installer smoke test; this recipe instead tests pacman lifecycle.
- Fresh pacman install, pkgrel 1→2 upgrade, removal and reinstall passed. Fixture
  GUI preferences and a local data marker survived byte-for-byte. This does not
  establish physical migration of a running private installation.
- Installed CLI help, no-device desktop diagnostics, Face listing, twelve font
  entries and offscreen Qt initialization passed as a fresh test user.
- `pacman -Qkk lumi` reported **zero altered files** after install and reinstall.
  No user service was automatically enabled. Service verification and
  `udevadm verify` passed; rule syntax verification is not a physical ACL test.
- Archive inspection found the intended `/usr` files and package metadata, with
  no home, `/etc`, traversal or private-environment paths. All **112 application
  resources** matched the previously audited installed rc18 wheel byte-for-byte.
  The recipe hash matched `.BUILDINFO`.
- Two independent clean builds at `/build`, with
  `SOURCE_DATE_EPOCH=1796182200`, produced byte-identical archives. A comparison
  at `/build` versus `/repro` differed only in `.BUILDINFO` build/start paths and
  the corresponding `.MTREE`. This is same-environment reproducibility evidence,
  not independent builder or cross-platform qualification.
- Static Python correctness/security checks, recipe shell syntax, desktop entry
  validation and source archive inclusion checks passed. All six packaging
  inputs/docs are included by MANIFEST; generated packages are excluded.

Candidate SHA-256:

```text
2ec3949f3a1ffdb62d4e88d3b379d99f32510f77fdeba8e48c54a1108f4ca9cc  lumi-0.2.0rc18-1-any.pkg.tar.zst
```

The unsigned package, checksums, recipe snapshot, raw logs, namespace/lifecycle
scripts and result JSON are retained privately under
`~/.local/state/lumi/validation/20261201-arch-package/`. It is not a published
release, signed distribution channel, AUR upload or accepted Arch package.

## Lint findings

After installing the candidate inside the disposable environment, `namcap`
reported no errors and four warnings:

- `diagnostics.system_checks` and `diagnostics.report` are reported as missing
  modules. They are attributes of the included `lumi.diagnostics` module used
  through an internal import; installed diagnostics and tests resolve them.
- `ffmpeg` and `systemd` are reported as potentially unneeded dependencies.
  Lumi invokes ffmpeg/ffprobe for media conversion/preview, and systemctl for
  persistent owner startup. The package also supplies a user service and device
  rules. They remain declared dependencies.

Before installation, namcap additionally reported the package's own modules as
uninstalled dependencies. The installed check resolved those warnings. No lint
suppression or fake check status was introduced.

## Remaining release/adoption work

The candidate grants active-session access only to known serial/VID/PID pairs;
headless access through uucp is an explicit administrator choice. Physical
asleep/awake/reset/reconnect testing, a real private-install migration and local
override reconciliation remain pending. The working host's existing rules and
installation were retained. See [installation/migration guidance](../../packaging/arch/INSTALL-ARCH.md).

Select a qualified published source release, complete provenance review for all
assets, repeat devtools validation, and obtain an interested Arch maintainer's
admission/packaging decision before claiming official availability. Hosted
Actions remains an external release blocker (#27); physical lifecycle checks
remain #10. No external maintainer proposal was sent.

## Completed rc18 soak, checked during packaging

The separate eight-hour observation completed at about 22:02 PST with **481
samples**, **one owner**, no read errors, playback reported active throughout and
no recorded application-stage failure deltas. Owner CPU averaged **1.485% of one
core**; RSS ranged **55.42–58.81 MiB**, ending **57.93 MiB**. There were **626 timing
fallbacks** and 627 conservative transfers; missing-reply investigation remains
open. The packaging work began after this observation completed.

Raw data and the automatic report remain in
`~/.local/state/lumi/validation/20261201-usb-soak/`. This sampled telemetry result
does not establish physical visual/lifecycle behavior, absence of kernel USB
errors or wall-power consumption. It does not erase the separate usbmon findings.
