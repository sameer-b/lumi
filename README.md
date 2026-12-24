# Lumi

**Lumi is the open-source replacement for ID-COOLING's LCD software on Linux.**

This community fork builds on [Waldo Kilian's Lumi](https://github.com/waldokilian2/lumi).
Work here prioritizes dependable installation, connection recovery, and shared,
customizable display faces. See the [roadmap](docs/ROADMAP.md),
[contribution guide](CONTRIBUTING.md), and [compatibility evidence](docs/COMPATIBILITY.md).
This branch contains the ongoing [full Rust port](docs/RUST_PORT_STATUS.md).
Its source install/uninstall bootstraps run Rust; the Python release instructions
below describe the stable reference. Native qualification and package limits are
documented in [NATIVE-INSTALL.md](packaging/arch/NATIVE-INSTALL.md).
The offline gallery includes sixteen Faces: clocks, telemetry, Glass/RGB, colorful,
maximalist and minimalist collections. Search, customize and apply them over your
media, or share complete `.lumiface` bundles. See the [Faces guide](docs/FACES.md)
and [collection previews](docs/FACE_COLLECTIONS.md).

ID-COOLING's official customization software is **Windows-only** — Lumi brings
full control of the round display to Linux. Show images, GIFs, and videos on
your AIO cooler's screen, position them in a live round preview (drag / zoom /
rotate), then push them to the panel. Open-source and built natively for Linux.

![Lumi](ui_preview.png)

> **Built for:** the ID-COOLING **Space Series AIO** (SL240, SL360, …) — liquid
> CPU coolers with a built-in 2.1" round LCD. Also compatible with other rev C
> panels (SAMA / TURZX) and anything speaking the same USB-CDC serial protocol.

## Features

- **Faces gallery** — search/filter built-in or imported Faces over your media;
  preview changes immediately, with queued/applying/retry feedback and last-applied
  timestamps. Configure refresh delay from 2–60 seconds or keep the Face default.
- **Offline font picker** — search twelve bundled open-source font families,
  preview them on your Face, and choose defaults or per-layer fonts. Shared Faces
  include their selected font files and licenses.
- **Visual Face editor and sharing** — snapped layers, reusable groups, palettes,
  literal variables and attributed image/font bundles. Save and apply user Faces
  in place, with conflict protection. Give each text layer its own background,
  opacity, pixel padding/radius, border color and thickness. Browse verified community
  Faces on demand, import a local copy and apply it through the same owner.
- **Live round preview** — load an image, GIF, or video, then **drag to pan,
  scroll to zoom**, and rotate (0 / 90 / 180 / 270°). What you see is exactly
  what shows on the device, corners clipped by the bezel.
- **One-click upload** — images, GIFs, and videos are transcoded (ffmpeg →
  480² H.264, 24 fps) and pushed to the panel's media library, then loop.
- **Stored-media browser** — list and play anything already on the device.
- **Brightness, screen on/off, and power off.**
- **Live overlays** — render a clock or configurable CPU frequency, CPU
  temperature, and GPU temperature over the playing media. Select sensors and
  set each readout's position, font size, text/background color, and background
  opacity in the GUI. Lumi refreshes the overlay while the panel plays the
  video underneath.
- **Autostart + clean shutdown** — an optional daemon resumes your last media on
  boot and turns the panel off when the PC shuts down.
- **Persistent settings** — brightness and last media survive restarts.

## Supported panel

Lumi was built and tested against the **ID-COOLING Space Series AIO** (e.g.
SL240 / SL360) — the **2.1" round (480 × 480)** rev C USB-CDC panel built into
those coolers. The whole app is tailored to it: a live round preview, a
circle-masked media pipeline, and a 480² H.264 transcode.

The underlying rev C serial transport is resolution-agnostic (vendored from
[turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python)),
so other rev C sizes from the same family (2.8" / 3.5" / 5" / 8.8") *can* be
targeted with `lumi --size` / `--width` / `--height`, but they're **untested**
and the round-focused UI isn't designed for the rectangular panels.

The panel enumerates asleep as `1a86:ca21` ("UsbMonitor", serial `CT21INCH`);
Lumi wakes it and it re-enumerates as `1d6b:0121`. All of this is automatic.

## Install (Linux)

Arch packagers can build the [native package candidate](packaging/arch/INSTALL-ARCH.md).
It has clean Arch build and pacman lifecycle coverage, but is not yet available
in Arch's official repositories. Existing per-user installs need the documented
migration; see the [official repository adoption plan](docs/ARCH_DISTRIBUTION.md).

Install Python 3.9 or newer with venv support and your distribution's **ffmpeg**
package (including **ffprobe** and the **libx264** encoder). The installer checks
these prerequisites before changing an existing installation. Desktop dependency
availability also depends on the Python version; see [compatibility](docs/COMPATIBILITY.md).

Download the numbered [preview release](https://github.com/sameer-b/lumi/releases),
verify its checksums, and extract the source archive, or clone this repository.
The preview has automated installation coverage; native desktop and physical
validation remain tracked in [issue #10](https://github.com/sameer-b/lumi/issues/10).
From the extracted folder or checkout, run:

```bash
./install.sh
```

The install is self-contained under your home directory (environments under
`~/.local/share/lumi/versions/`, with `lumi` placed on `~/.local/bin`), so you
can **move or delete this folder afterwards**. Open **Lumi** from your Linux
application menu or run `lumi gui`. The installer may request sudo for:

1. A udev rule so the panel is accessible without root.
2. `loginctl enable-linger` if you enable the daemon's boot/shutdown integration.

Then `lumi` works in any shell (fish / bash / zsh) with no activation.

### Updates and rollback

For a pacman installation, manage upgrades and verified package downgrades with
pacman. The private-environment `lumi rollback` command is refused from a system
copy before it changes files or services. Follow the
[Arch migration guide](packaging/arch/INSTALL-ARCH.md) for installation-method recovery.
The staged-install instructions below apply to the per-user installer.

Run `./install.sh` from the new download or checkout. The installer builds a
separate environment and checks dependencies and desktop imports while the
current version keeps running. It then briefly stops a running user service,
atomically switches the launcher, and verifies the new owner's process and
control API before retaining the previous version for rollback. A failed
activation restores the previous selection and attempts to resume its service.

```bash
lumi rollback             # restore the previous environment; can toggle back
./install.sh --rollback   # recovery when the installed app cannot start
./install.sh --no-daemon  # install without configuring a new user service
```

Restart the GUI after rollback. If the selected older version predates the
`rollback` command, use `./install.sh --rollback` from the newer download, or
`~/.local/share/lumi/previous/bin/lumi rollback` to switch back to the newer version.

`current` and `previous` links identify the selected environments. Existing
`~/.local/share/lumi/venv` installations migrate without moving that directory,
so their absolute console-script paths continue to work. Settings and media
are preserved; rollback selects application code, not an older configuration.
System prerequisites such as ffmpeg, udev permissions, and user linger are not
rolled back. Older environments are retained to avoid removing code still used
by an open GUI. Use `lumi cleanup` to preview protected cleanup and `--apply` to
remove verified inactive builds; cleanup is never automatic. Uninstall removes
all installed environments while retaining settings/media unless `--purge` is used.

If the installer is interrupted during activation, the next install or rollback
uses its recovery journal before making another switch. A manually started
owner must be stopped with `lumi service stop` before activation. Two installers
or an installer and uninstaller cannot change the installation simultaneously.

## Quick start

```bash
lumi gui                  # the desktop app (main interface)
lumi doctor               # read-only dependency, permission, and service checks
lumi info                 # detect the panel + show sub-rev / ROM
lumi brightness 60        # 60 % backlight
lumi video clip.mp4       # transcode → upload → loop
lumi image photo.jpg      # convert → upload → show
lumi gif anim.gif         # GIF → MP4 → upload → loop
lumi ls video             # list videos on the device
lumi ls images            # list images on the device
lumi play SPACE_03.mp4    # play a stored clip
lumi --help               # everything else
```

### The GUI

`lumi gui` opens the main window:

- **First launch** — Setup checks dependencies, service health, and USB
  permissions in the background. Follow any repair steps, then choose **Open
  Faces**. Later launches open Faces; the **Setup** tab stays available for
  troubleshooting and copying a diagnostic report. See [setup help](docs/SETUP.md).
- **Faces tab** — click a face to apply it, customize its accent and CPU frequency
  unit, edit a copy visually, import/export JSON or `.lumiface` bundles, or browse
  the opt-in community catalog. Previews use sample readings. Physical transfers
  still take roughly ten seconds; the latest pending selection replaces earlier ones.
- **Media tab, left** — the round preview. **Load Media…**, position it (drag / scroll /
  rotate), then **Apply to Panel**.
- **Media tab, right** — brightness, Screen On / Off / **Power Off**, and the list of stored
  videos (double-click to play).
- **Media tab, bottom** — a log of the serial traffic (ACKs, transcodes, errors).

One background service owns the serial port. The GUI and CLI send it local
requests; opening or closing the GUI does not restart playback, power-cycle the
panel, or transfer ownership. Serial commands and overlay frames use one queue.
An accepted upload finishes even if its client disconnects.

The GUI and device commands start the installed user service when needed. For
manual installations without a user unit, they start a detached `lumi daemon`;
its logs are in `~/.cache/lumi/service.log`. Use `lumi service status` to inspect
the owner and `lumi service stop` to finish any active transfer and stop it.
These two inspection/control commands do not start a stopped service. A later
GUI or device command starts the service again.

After upgrading from a version that transferred ownership between GUI and
daemon, close the old GUI before installing. The installer stops and restores
an already running user service, including with `--no-daemon` (which skips new
service setup). Stop a manually started owner with `lumi service stop` before
upgrading. If you update the package without the installer, run
`systemctl --user restart lumi.service` once.
The new client reports an unavailable control socket if the old daemon is still
running; it does not stop that daemon automatically.

## Autostart + clean shutdown

The install enables a systemd **user** daemon that:

- On **boot**: wakes the panel and resumes the last media you applied.
- On **shutdown**: sends a power-off so the panel goes dark.

Logs: `journalctl --user -u lumi -f`. Control: `systemctl --user {start,stop,restart} lumi`.

`lumi off` blanks the backlight while preserving the connection. Stopping the
service powers the panel down after the active operation finishes. Device target
options (`--port`, `--size`, `--width`, `--height`, `--reset`) configure `lumi daemon`;
ordinary client commands use that owner's device. Stop an existing service before
running a manually configured owner; a second owner is rejected.

## Uninstall

```bash
./uninstall.sh            # removes app + service + environments; keeps your settings
./uninstall.sh --purge    # also wipes ~/.config/lumi + ~/.local/share/lumi
```

It stops/disables the service, removes the `lumi` command and the persistent
environments, and (with sudo) the udev rule. Your brightness/last-media settings are kept
by default so a reinstall resumes where you left off; `--purge` wipes them.

## Orientation

2.1" round panels are typically mounted rotated 90° CCW, so Lumi pre-rotates
content clockwise by default (`--rotate 90` on the CLI; a dropdown in the GUI).
Override with `--rotate 0|90|180|270` if your panel is mounted differently.

## Live overlays

The **Faces** tab offers shareable layouts without editing application code.
Faces are overlays: existing media keeps playing. The **Overlay** tab retains
the configurable sensor editor and legacy layouts. See [Faces](docs/FACES.md)
for authoring, sharing, sensor mapping, and recovery details.

### Configurable sensor readouts

Open the **Overlay** tab and choose **Configurable sensors**. Each readout has
a checkbox, a sensor selector, X/Y position, font size, text color, background
color, and background opacity (0–100%). Text remains opaque when the background
is made transparent. CPU frequency also has a **Unit** selector for **MHz**
(the default) or **GHz** (shown with two decimal places).
Click **Refresh available sensors** to discover individual CPU cores and
temperature channels. **Automatic** uses the representative CPU/GPU reading;
you can choose a specific channel or GPU instead. Automatic CPU frequency uses
the **highest current core frequency**, rather than the average across cores;
if per-core readings are unavailable, it falls back to the system CPU frequency.
You can still select an individual core. Positions are the text center
in the 480 × 480 panel coordinates (240, 240 is the center); font sizes are
in panel pixels. Use the round preview to keep text inside the bezel.
Readouts default to compact dark backings for legibility and to stay within the
panel's overlay mask limit; customize them using the background controls.

![Configurable sensor overlay controls with demonstration readings](docs/sensor-overlays.png)

Changes update the preview and are saved immediately. Click **Apply Overlay to Panel**
to activate them on the display. The daemon restores the saved readouts after
the GUI closes. Unavailable or disconnected sensors display `--`.

The installer includes `psutil` for CPU frequency and Linux temperature sensors.
For a manual installation, use `pip install '.[gui,sensors]'`. Installing your
distribution's **lm-sensors** package adds temperature channels via `sensors -j`.
NVIDIA temperatures are also read through **nvidia-smi** when it is available.
Available channels depend on the hardware and installed drivers.

Settings live in `~/.config/lumi/overlay.json` under `stats`, keyed by
`cpu.freq`, `cpu.temp`, and `gpu.temp`. Each stores `enabled`, `source`, `x`,
`y`, `size`, `color`, `background_color`, and `background_opacity` (percent).
CPU frequency also stores `unit` (`MHz` or `GHz`);
the selected layout is `"layout": "sensors"`.

Live readings require Lumi to keep running. When the GUI closes, an enabled
`lumi.service` resumes the overlay in the background. Manual installations can
enable the installed user service with `systemctl --user enable --now lumi`.
On the tested 2.1" panel, full overlay transfers result in updates roughly every
10 seconds, despite the layout's two-second polling interval. The new persistent
owner removes the GUI/daemon handoff code; physical continuity and soak testing
of this architecture remain pending. Other panels and firmware versions have
not been tested.

### Clock overlay

Lumi can render a **live clock over a playing video** — the same feature the
official Windows app offers on this panel.

The mechanism (reverse-engineered from the official app and verified on the 2.1"
rev C, ROM 89): while a video plays from device storage, Lumi sends two commands
that establish a **persistent overlay layer** on top of it —

* **cmd 202 (0xCA)** — the overlay *colours* (the full 480×480 frame, raw BGRA);
* **cmd 208 (0xD0)** — the *visibility mask* (the regions where the overlay is
  opaque, i.e. where the clock is), so the video shows through everywhere else.

The overlay persists until re-sent, so the clock only needs refreshing when its
digits change (once a minute for `HH:MM`). It runs from the daemon, so it stays
on after you close the GUI.

```bash
lumi overlay            # enable the selected overlay in the background service
lumi overlay --bg IMG   # clock over a static image instead of video
lumi overlay --on       # enable the overlay, then exit
lumi overlay --off      # disable it, then exit
```

- **GUI:** choose *Clock* in the Overlay tab and enable the overlay; it is
  drawn on the panel and mirrored in the round preview.
- **Config:** `~/.config/lumi/overlay.json` selects the layout:

  ```json
  {
    "enabled": true,
    "layout": "clock"
  }
  ```

Additional layouts can be added as widget specs in JSON files under
`~/.config/lumi/overlays/`. For example, save this as `custom-clock.json`,
then select **Custom clock** in the GUI:

```json
{
  "id": "custom-clock",
  "label": "Custom clock",
  "interval": 1.0,
  "widgets": [
    {"type": "text", "data": "clock.time", "pos": [240, 240],
     "size": 60, "color": "#FFFFFF", "plate": {"alpha": 255}}
  ]
}
```

Background opacity is encoded in the RGBA overlay and shown in the preview.
The panel's visibility mask has a binary alpha threshold, so low-opacity edges
and intermediate blending can differ from the preview depending on firmware.

> Technical note: the overlay colours/mask commands (cmd 202/208) are distinct
> from the *primary* bitmap command (cmd 200/0xC8), which the video decoder
> output covers. Sending cmd 200 over a playing video does nothing visible and
> must not be hammered (it can desync the panel — recover with `sudo usbreset
> 1d6b:0121` or a replug).

## How media is stored (power-user notes)

The device runs Linux and stores media in its onboard flash:

```
/mnt/SDCARD/video/   video library (clips loop on play)
/mnt/SDCARD/img/     image library
/mnt/UDISK/...       USB-disk media (if present)
```

- Uploaded videos keep the source name; re-uploading the same name **overwrites**.
- `lumi ls <path>` lists any device directory.
- The serial protocol has **no file-delete command** in the stock app (its delete
  button only removed local references). Lumi additionally implements a delete
  opcode to actually free space — see `lumi rm --help`.

## Troubleshooting

Repeated video/positioning operations reuse verified conversions; identical
uploads can reuse media known to the current owner connection. `lumi cache`
shows bounded conversion-cache use and `lumi cache clear` removes regenerable
outputs without deleting saved media. See [caching](docs/CACHING.md).

Settings saves are atomic and keep a validated backup. Corrupt files are left
intact on read, with recovery from `.bak` when possible. Newer configuration
schemas are refused rather than overwritten. See [settings recovery and
compatibility](docs/SETTINGS.md) before manually replacing or deleting files.

Start with `lumi doctor --desktop`. This does not open, wake, or reset the panel.
Use `lumi doctor --json` for a report you can attach to a bug; review device paths
and logs before sharing. Blocking errors return exit code 1; optional dependencies,
absent hardware, and an inactive daemon produce warnings. `--desktop` requires
the GUI and sensor dependencies. Diagnostics do not prove that a face appeared
on the screen or that USB reset permissions are available.

- **"could not open port / No such file"** — the panel is asleep or mid-wake.
  Retry; Lumi wakes it automatically and retries several times.
- **Permission denied on the serial port** — make sure the udev rule is installed
  (`sudo cp 99-lumi.rules /etc/udev/rules.d/ && sudo udevadm control --reload &&
  sudo udevadm trigger`), then unplug/replug the panel.
- **Wrong video on restart** — apply the media you want from the GUI (or
  `lumi play <name>`); Lumi persists the last-applied media for resume.
- **Panel didn't turn off at shutdown** — ensure the daemon is running
  (`systemctl --user is-active lumi`) and linger is enabled
  (`loginctl show-user $USER | grep Linger`). The service owns the panel even
  while the GUI is open. Manually detached services do not provide systemd's
  shutdown lifecycle; install/enable the user unit for shutdown integration.
- **Stats freeze / panel write times out** — Lumi now resets the affected
  panel's USB connection after a failed reconnect and resumes live updates.
  Re-run `./install.sh` to update older udev rules; the USB recovery needs
  access to the panel's USB device node as well as its serial port. Resets
  are limited to known panel IDs on the failing serial port and have a
  one-minute cooldown.

## Development checks

Use `lumi perf --json` to read performance measurements from a running service,
or `lumi benchmark --frames 120 --json` for a synthetic Face benchmark without
hardware. See [performance measurement](docs/PERFORMANCE.md) for stages, baseline
results, and comparison instructions.

```bash
python -m pip install '.[gui,sensors,test]'
QT_QPA_PLATFORM=offscreen python -m pytest
```

Tests use simulated sensor backends and serial connections; no panel or root
access is required. GUI tests are skipped if PySide6 is not installed.
Physical-panel checks should also cover applying a layout over a playing video,
changing media, disabling/re-enabling the overlay, and closing/reopening the
GUI while the user daemon is enabled.

## Credits & license

GPL-3.0-or-later. The rev C serial transport in `src/lumi/lcd/` is vendored from
[`turing-smart-screen-python`](https://github.com/mathoudebine/turing-smart-screen-python)
(GPL-3.0-or-later, © Matthieu Houdebine et al.). The media pipeline, GUI,
round-preview, and device-storage support are original to Lumi.

Try three bundled [glass-inspired themes](docs/GLASS_THEMES.md): Glacier, Midnight
and Orchid. Pick one in **Faces** and apply it over your current media.

For neon styling, try the [RGB Faces](docs/RGB_THEMES.md): Spectrum, Pulse and
Arcade, with rainbow edging, bundled typography and performance readouts.

Supported owners negotiate display-preserving installer handoffs, avoiding a
power-off/wake cycle during upgrades. Default service stop and system shutdown
still power the panel off. `lumi service stop --keep-display` is available for
intentional handoffs; it requires a capable owner. Older installations retain
the existing stop/reconnect path until upgraded.

Run `lumi cleanup` to preview old managed installations; `lumi cleanup --apply`
removes verified inactive builds while keeping current, rollback, running
Python/Lumi environments and one extra newest inactive build. `--keep N` changes
extra retention. Settings/media stay outside cleanup; unknown directories and
pending activation recovery are preserved. Cleanup is explicit, never automatic.

Fresh installations include the [Performance default setup](docs/DEFAULT_SETUP.md).
Existing configurations are preserved; use the packaged personal backup tool
before reinstalling the OS. Private video stays in personal backups; see
[backup and restore instructions](docs/DEFAULT_SETUP.md).
