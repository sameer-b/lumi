# Desktop launch and setup

Run `./install.sh` from a Lumi download or checkout. It prepares and verifies a
separate environment before selecting it, creates the `lumi` command, and adds
**Lumi** to your Linux application menu. The launcher opens the desktop app
without a terminal and follows the selected installation after upgrades/rollback.
You can still launch it with `lumi gui`.

The first desktop launch opens **Setup**. Checks run in the background and show
installed tools, dependencies, known-panel permissions, and service health.
They enumerate USB metadata and inspect the local control API without opening,
waking, or resetting the panel. Separately, the app attaches to its panel service
as usual; the connection runs in the background and appears below the checks.

![Setup with simulated diagnostic results](setup.png)

Follow the next steps shown beside errors and use **Refresh checks** after
repairing them. **Reconnect panel** asks the existing service to connect; a ready
session is reused, and deliberately powered-off panels remain off. **Open Faces**
opens the gallery even when hardware is unavailable. Sample previews are usable
while the service connects. Media operations still need ffmpeg and an accessible
supported panel.

Opening Faces records that you have seen Setup. Later launches open Faces;
the **Setup** tab remains available. Checks run when that tab is first shown,
and again on request, rather than repeatedly polling hidden setup UI. Desktop
preferences live in `~/.config/lumi/gui.json` and use the same atomic saves,
schema guards, and recovery as other [settings](SETTINGS.md).

**Copy report** copies JSON with the same check names, statuses, messages, and
remedies as `lumi doctor --desktop`. Review paths before pasting it into an issue.
It does not send reports anywhere. You can also run `lumi doctor --desktop` in
a terminal; GUI import/startup errors can be diagnosed there when Setup cannot open.

## Installation details

The app-menu entry is `$XDG_DATA_HOME/applications/lumi.desktop`, or
`~/.local/share/applications/lumi.desktop` by default. Relative XDG data paths
are ignored. The installer uses a stable absolute launcher path, so it works
without adding `~/.local/bin` to the desktop session's PATH. Its icon uses the
desktop's `video-display` theme icon. The entry follows the
[Desktop Entry specification](https://specifications.freedesktop.org/desktop-entry/latest-single/).

Desktop registration participates in the installer's activation journal: failed
activation restores the previous registration, and rollback retains a launcher
for the selected environment. An unrelated file or symlink at the same entry
path is refused before staging. The uninstaller removes the entry only when it
is a regular file carrying Lumi's ownership marker; unrelated entries are kept.
Changing XDG_DATA_HOME later does not move an existing entry.
Interrupted-install recovery requires the same XDG_DATA_HOME as that install.

The launcher is created by `./install.sh`, including `--no-daemon`. Installing
only the Python wheel does not register it in your desktop menu. Desktop menus
may take a moment to refresh; test `lumi gui` if the entry has not appeared.
Native menu/taskbar behavior on GNOME/KDE and physical first-run behavior remain
part of the [release checklist](RELEASING.md).
