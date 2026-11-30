# Compatibility and evidence

Lumi currently targets Linux and the 2.1-inch round 480×480 rev C panel used by
ID-COOLING Space Series coolers. This is display software; it does not control
the cooling pump or fans.

| Hardware | Evidence | Limitations |
| --- | --- | --- |
| ID-COOLING 2.1-inch round rev C, ROM 89 | Physical development testing of stored video, overlays, and USB recovery before the persistent-owner refactor | Full overlay updates roughly every 10 seconds; persistent-owner continuity/soak validation pending |
| Other rev C sizes and firmware | Transport has size options; no physical validation recorded here | Experimental; UI, empty-mask workaround, and media pipeline assume a round 480×480 panel |
| NVIDIA sensors | Parser fixtures | No physical NVIDIA validation recorded |

Known USB identifiers support detection; they do not establish that every device
using those identifiers is compatible. Firmware acknowledgments do not verify
visual output. Background opacity can differ from the preview because the
panel's mask is binary.

The automated matrix covers Python 3.9 core and Python 3.11/3.14 desktop on
Ubuntu runners. This describes configured CI coverage, not a claim that a
published release has passed on every environment. Python 3.9 is retained as
the existing core compatibility floor; it is not the recommended desktop setup.
The automated jobs use Ubuntu 24.04, install the built wheel outside the checkout,
and exercise real isolated staged installs/rollback. This is clean headless CI
coverage; native desktop/menu and physical-device validation remain release
tasks in issue #10. Version 0.2.0rc1 is a qualified preview, not a claim that
those native/physical checks passed.

For a new compatibility report, provide:

- Lumi version/commit, panel model, dimensions, and firmware if available.
- Distribution, Python version, desktop, and Wayland/X11.
- Cold boot, stored image/video, face/overlay changes, suspend/resume,
  unplug/replug, and shutdown results.
- Whether playback survived opening/closing the GUI and an overnight run.
- Relevant logs, visible output, and measured update cadence.

Use `lumi doctor` to inspect dependencies and serial permissions without opening
the panel. It does not validate USB reset permissions, firmware behavior, or
successful visual output. Record those separately on hardware.
