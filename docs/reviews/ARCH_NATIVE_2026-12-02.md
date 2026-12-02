# Native pacman migration qualification — December 2, 2026

The validated local `lumi-0.2.0rc18-1-any.pkg.tar.zst` candidate was installed
on the maintainer's CachyOS system. This is not official Arch repository
availability. The candidate checksum still matches
[the original package qualification](ARCH_PACKAGE_2026-12-01.md).

## Installation and handoff

Pacman installed Lumi and seven missing dependencies: pyserial, NumPy,
PySide6/shiboken6 and the BLAS/CBLAS/LAPACK libraries. The before/after inventory
shows **eight added packages, zero upgraded packages and zero removed packages**.
Existing Python and Qt versions already matched the candidate requirements.
Package repository signatures and local package policy were retained.

Before switching ownership, managed user launcher, desktop entry, service and
settings were backed up. The older environment remained running while the
package was installed. System-Python desktop diagnostics and a byte comparison
confirmed the installed package's **112 runtime resources** match the previously
audited rc18 wheel. No installer-generated environment was rebuilt or removed.

The existing keep-display shutdown capability released the old owner. Only the
confirmed managed user overrides were moved aside. The user manager was
reloaded and the packaged unit enabled and started. A four-minute independent
rollback timer was armed before handoff and cancelled only after the new owner
restored the same Face/media, advanced overlay frames and retained settings.
The old PID was 1165; the first native owner was 71315.

The active paths now resolve to:

- CLI: `/usr/bin/lumi`.
- Service: `/usr/lib/systemd/user/lumi.service`, enabled through the user's
  default target and executing `/usr/bin/lumi daemon`.
- Desktop entry: `/usr/share/applications/lumi.desktop`.
- Module: `/usr/lib/python3.14/site-packages/lumi/`.

The managed per-user launcher/desktop/service no longer shadow these paths.
The user's existing lingering preference was preserved. Three private
environments and their current/rollback metadata remain retained for recovery;
they are not the active installation. The private migration helper restores
the original overrides without replacing user data if rollback is needed.
Installed packages/dependencies are deliberately retained by that helper.

## Packaged USB access and fresh serial open

The earlier awake-node test established active-session ACL behavior. For the
native installation, the legacy `/etc/udev/rules.d/99-lumi.rules` was backed up
and retired so it could no longer override the package with mode 0666. The
package's serial-specific 70-prefixed rules are active.

For this machine's existing before-login/linger use, the documented `uucp`
option was selected and the maintainer account added to that group. This group
also grants access to other serial devices; it is an explicit local policy,
not a package installation hook or a new general-purpose device group.

Both identified panel nodes have **0660** and active-user read/write ACLs. A
fresh process was verified to belong to uucp and to have read/write access to
both nodes with the named user ACL temporarily removed. The active-session ACL
was restored immediately afterward. This establishes group-based permission
for a fresh process; it is not a full headless boot/session test. The current
lingering user manager retains its older group list until it is restarted or
the PC reboots, and uses the active-seat ACL in this session.

After that policy change, the native owner underwent a keep-display stop/start
so its new serial connection was opened under the packaged rules. It restored
the same Face/media with advancing overlays and **no stage failures**. The new
PID is 75889. This distinguishes the result from an old descriptor staying open
while permissions changed.

The maintainer confirmed: **“Yes, video and overlays look correct.”** All **13
monitored configuration/Face files** still match their pre-migration hashes.

## Verification and remaining limits

- Pacman integrity: **280 files, zero altered files**.
- Installed desktop/no-device diagnostics: successful.
- Offscreen system Qt initialization and twelve bundled font entries: passed.
- Same Face/media and advancing frames after migration and strict-rule restart:
  passed; no recorded application-stage failure counters.
- Current shell resolves only `/usr/bin/lumi`; the packaged unit is enabled.
- Previous launcher/unit/desktop, settings and interpreters are retained, and
  the migration rollback timer is inactive after success.

The application code is unchanged. Existing archive regression evidence is
**563 passed, one optional private-installer skip** in the preceding audit;
those tests were not falsely rerun or relabeled as a new application build for
this native evidence-only change.

Cold power-on, a fresh-credential early-boot native service, asleep/alternate
USB identities and the receiving maintainer's standard devtools build remain
separate checks. The prior warm reboot qualified the per-user rc18 owner;
it does not automatically qualify this changed installation path. Hosted
Actions and Arch maintainer adoption remain external gates. No second PC
reboot or hotplug test was manufactured for this record.

One packaging follow-up was found in static review: the global CLI's `rollback`
handler still invokes the per-user installer. Do not use it to manage this
pacman installation; use pacman package rollback or the retained migration
recovery instead. A package-aware guard is required before broader distribution.

Private package inventory, backups, migration/access helpers, samples,
diagnostics, integrity report and rollback metadata are under
`~/.local/state/lumi/validation/20261202-arch-native/`.

The rollback-command follow-up was resolved by rc19; the current installation
and package rollback tests are recorded in [guard qualification](PACKAGE_GUARD_2026-12-02.md).
