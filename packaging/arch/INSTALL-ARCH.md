# Arch package candidate

This is an independently built qualification candidate, not an Arch official
repository package. The recipe pins the existing rc19 application commit and
checksums every input. Arch acceptance and physical lifecycle validation remain
pending. No AUR helper is required.

Build in a clean official Arch environment with the declared dependencies:

```sh
extra-x86_64-build
namcap PKGBUILD lumi-0.2.0rc19-1-any.pkg.tar.zst
```

The normal alternative inside an already clean, provisioned build environment is
`makepkg --cleanbuild`. Build as an ordinary user. Do not skip checks or install
dependencies with pip. The test suite runs against a wheel staged in a temporary
prefix; one optional private-installer smoke test needs a separate pip/venv
environment and is intentionally skipped here. Pacman lifecycle tests qualify
this installation method separately.

Install a verified local candidate with `sudo pacman -U /path/to/lumi-*.pkg.tar.zst`.
The package does not enable/start Lumi. Fresh settings begin with the bundled Performance Face and 100% brightness. Saved user settings always take precedence. See `DEFAULT-SETUP.md` under `/usr/share/doc/lumi/` for the personal backup/restore tool. For a fresh installation:

```sh
/usr/bin/lumi doctor --desktop --no-device
systemctl --user enable --now lumi.service
/usr/bin/lumi gui
```

Starting the service accesses the panel. Enable it only when ready. Package
upgrades replace files without automatically restarting a running owner. Close
the GUI and restart the service at a convenient time after upgrading. Never run
the per-user `install.sh` or `uninstall.sh` to manage a pacman installation.
The package refuses private-environment `lumi rollback` before changing files
or services. Use pacman to install a previously verified package instead.

## Migrating an existing per-user install

Do this during a maintenance window with the panel visible. Do not migrate an
installation during a soak or another validation run.

1. Record `type -a lumi`, `systemctl --user cat lumi.service`, and the active
   environment links under `~/.local/share/lumi/`. Back up that directory and
   the actual settings/data locations in use, including XDG overrides. Keep
   source media, local Faces and the old interpreter available for rollback.
2. Close all Lumi windows and stop the existing owner through its current
   service/CLI. Confirm it has exited before starting another interpreter.
   Stopping can turn the panel off; allow the existing shutdown timeout.
3. Inspect and move aside only confirmed Lumi-managed overrides, retaining
   their original paths in the backup: `~/.local/bin/lumi`,
   `~/.config/systemd/user/lumi.service`, and the `lumi.desktop` entry under
   `${XDG_DATA_HOME:-$HOME/.local/share}/applications/`. A user-provided service
   may intentionally differ; preserve and review it rather than deleting it.
4. Inspect any existing `/etc/udev/rules.d/99-lumi.rules`. A later legacy rule
   can still grant broad access despite the new package's earlier rule. Back it
   up and reconcile it as an administrator; do not remove unrelated local
   policy. Reload rules after reconciliation, refresh the identified panel's
   permissions during attended maintenance, and verify access. No package hook
   triggers or disconnects hardware.
5. Install the package, run `systemctl --user daemon-reload`, and confirm the
   service now resolves to `/usr/lib/systemd/user/lumi.service` with
   `ExecStart=/usr/bin/lumi daemon`. Use `/usr/bin/lumi` explicitly for initial
   diagnostics. Preserve existing enablement/linger preferences deliberately.
6. Start one owner, verify settings/media/Faces, and perform the physical
   suspend/resume tests. Deliberate hotplug recovery testing is deferred under
   the current project scope. Do not remove the retained per-user environment
   until this migration is qualified. A legacy enabled unit's symlink may
   point to the moved user unit: inspect/recreate enablement for the system
   unit after confirming the intended service.

To roll back, stop the packaged owner, restore the backed-up launcher, service,
desktop entry and device policy, reload the user manager, and start only the
retained installation. Keep settings backups because later application versions
may write data that earlier versions cannot read. `pacman -R lumi` removes
package-owned files; it does not erase home-directory settings or Faces.

## USB policy and known limits

The candidate rules match known VID/PID **and serial** pairs, use `0660`, and
grant active-seat access through `uaccess`. They precede `73-seat-late.rules`.
Unknown serials receive no new access; report actual identifiers for review
instead of widening rules to all generic USB gadgets. This rule set still needs
remaining asleep/reset and fresh-credential headless qualification. Deliberate
hotplug recovery testing is deferred.

Headless or linger operation may lose active-seat access. The rules name the
existing `uucp` group as an explicit administrative option. Membership grants
access to other serial devices as well; administrators should choose the access
policy appropriate to their machine. The package does not add group members,
enable lingering or modify local `/etc` overrides.

Use `python3 /usr/share/doc/lumi/backup_setup.py` to save settings, user Faces/assets, brightness and the selected local video before reinstalling the OS. Copy the generated archive and SHA256 sidecar to external storage; neither the archive nor video is shipped in the package.

The application and included font assets retain their GPL/OFL licensing. Files
authored in this packaging directory are available under the included 0BSD
license; this does not relicense the application.
