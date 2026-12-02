# Package-aware commands — rc19 qualification

## Problem and resulting behavior

The native rc18 CLI still invoked the retained per-user installer for
`lumi rollback`. That could switch launchers/services back to a different
installation method. Rc19 refuses this path before constructing installer state.
The installed installer module also refuses package-owned install/rollback
entry points. No install locks, activation journal or service change is needed
to report the error.

`lumi.package_install` checks the loaded module's location and queries the
absolute system pacman binary for ownership. A module inherited through
system-site-packages remains package-owned. Failed, unavailable or ambiguous
system ownership produces an explicit refusal rather than a private-install
fallback. Source/staged/private copies retain their existing installer behavior.

Dependency and serial-permission remedies now match the installation method.
Package users receive pacman, packaged 70-lumi.rules and credential guidance;
private users retain the existing source-installer remedy. The standalone source
diagnostics still runs with `python -S` before third-party dependencies exist.

## Regression and ownership evidence

- Built wheel installed outside the checkout, with tests from its source archive:
  **581 passed, one optional private-installer skip**.
- The skipped test was run separately with the actual wheel: **one passed**,
  exercising real staged environments, verification, activation and rollback.
- Core-only wheel, with Qt and psutil confirmed absent: **524 passed, 58 skips**
  for optional GUI cases, a missing system-font fixture and the separate installer
  smoke. The Arch check environment explicitly supplies that fixture font.
- Pinned static/security checks and minimum-Python syntax checks passed. The
  hosted Python matrix is still blocked (#27); no local run is substituted for
  an unavailable hosted status.
- The Arch recipe's full check passed **581 tests with one optional skip**.
  A real pacman-owned installation then refused five entry points, including the
  installed module, standalone installed script and an inheriting virtual
  environment. The complete retained-install fixture snapshot was unchanged;
  no install lock or activation journal was created.

Namcap reported no errors and five explained warnings: the three attributes
`diagnostics.system_checks`, `diagnostics.report` and
`package_install.installation_context` are standalone sibling imports, not
missing external modules; installed/source entry-point tests exercise them.
The other warnings are ffmpeg/systemd dependencies invoked through external
commands and service/device integration. No lint suppression was added.

## Native update and package rollback

The authorized native cycle completed **rc18 → rc19 → rc18 → rc19**. Each owner
restored the same frozen Face/media, advanced overlay frames and retained the
monitored configuration/private pointers with zero recorded stage failures.
At both rc19 stages, the actual `lumi rollback` command returned 1 with a package
manager remedy, leaving the owner PID and retained private state unchanged.

The initial native-cycle candidate has SHA-256
`c68469a25cb098b21fd023b7587d69f7562699c42200397beec1ccf3104e57f9`.
It is retained separately in `initial-native-candidate/`. The final candidate
clarifies the installation guide's deferred hotplug scope and uses the source
commit timestamp for reproducible packaging. Its **application code is identical**
to the cycle-tested candidate. The final package was reinstalled and ownership,
guard behavior, resource bytes and integrity checked again.

The source commit is **`0b8d1da12a873acde540882c933f325610b87e36`**, with source
archive SHA-256 `b181aaf66b979c38e5ae1ee5a0bd4ec2008d9b4c3a108f9cb752e2247e807f7c`.
Two final independent clean rebuilds at the same path and recorded environment,
using `SOURCE_DATE_EPOCH=1796229414`, produced identical packages:

```text
47f80042b32996e23f778eae22a6af7a8075d4ef5ccf788c26dffeae03b419e0  lumi-0.2.0rc19-1-any.pkg.tar.zst
```

The native installation contains **283 package-owned files, zero altered files**.
All **113 runtime resources** match the audited wheel. Relative to rc18, only
`__init__.py` (version), `cli.py`, `diagnostics.py` and `installer.py` changed,
and `package_install.py` was added. Rendering, sensor, font/artwork, settings and
transport resources did not change. The final owner is the enabled packaged
service; no new visual qualification is inferred from telemetry alone.

Raw tests/builds, source/archive checksums, ownership fixtures, native phase
samples and package rollback logs are retained privately under
`~/.local/state/lumi/validation/20261202-package-guard/`.

## Remaining gates

This local candidate is not an official Lumi release or an accepted Arch
repository package. Hosted execution/publication, the receiving maintainer's
standard devtools build/adoption decision, native early boot with refreshed
group credentials and remaining hardware identities remain open. The prior
warm-reboot and suspend observations keep their original scope and limitations.
