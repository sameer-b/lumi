# Default setup and personal restoration

New installations use the **Performance** Face: Oxanium Regular, 12-hour time,
one-decimal fastest-core GHz, CPU/GPU temperatures and CPU/RAM load. The neon
accent, per-readout black backgrounds, padding/radii/positions and 100% brightness
were captured from the maintainer's working setup. Sensor availability depends
on the machine; missing sensors retain placeholders. No private video is bundled.
Existing user settings take priority on upgrades. Setup diagnostics still appear
on a fresh desktop installation.

Choose **Reset defaults** in Faces to return to the Performance Face, or use:

```sh
lumi face defaults
```

This changes the overlay; it does not reset brightness, video, other saved Faces
or application history. The new brightness default only matters when no saved
brightness is available.

## Personal backup after an OS reinstall

Create or refresh a private setup backup before changing or reinstalling the OS:

```sh
python3 /usr/share/doc/lumi/backup_setup.py
```

The package writes a timestamped archive and SHA256 beside each other under
`~/Documents/`. Copy both to external storage before erasing the OS disk. A
backup contains `manifest.json`, `restore.py`, a README and a `files/` tree with
config, Face assets and the selected local video. The public repository contains
the portable default and backup tool, not your private backup/video. The
source-archive equivalent is `python3 tools/backup_setup.py`.

Install Lumi without starting its service, extract your backup, then run from
the extracted folder:

```sh
python3 restore.py --check
python3 restore.py
systemctl --user enable --now lumi.service
```

The standard-library restore utility checks sizes and SHA256 for every payload
before writing. It adjusts the saved local video path to the new account while
preserving the panel's stored filename. The same panel normally retains video
through an OS reinstall; if its storage was erased, the backup README provides
the upload command for its included source clip.

If settings already exist, stop Lumi and use `python3 restore.py --replace`.
Conflicting files are backed up under `~/.local/state/lumi/setup-backups/` before
replacement. Paths outside Lumi's config/assets/media locations and symlinks are
refused. The tool also refuses a running control socket. It does not install
Lumi, alter USB permissions or change system service files.
