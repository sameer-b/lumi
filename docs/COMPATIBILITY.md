# Compatibility and evidence

Lumi currently targets Linux and the 2.1-inch round 480×480 rev C panel used by
ID-COOLING Space Series coolers. This is display software; it does not control
the cooling pump or fans.

| Hardware | Evidence | Limitations |
| --- | --- | --- |
| ID-COOLING 2.1-inch round rev C, ROM 89 | User-confirmed video/overlays with the persistent owner and native pacman package; completed eight-hour observations; attended suspend and warm reboot | Missing replies retain conservative waits; suspend needed a timeout/reset and about 22 seconds to its first completed overlay. Cold power-on and native fresh-credential early boot remain pending |
| Other rev C sizes and firmware | Transport has size options; no physical validation recorded here | Experimental; UI, empty-mask workaround, and media pipeline assume a round 480×480 panel |
| NVIDIA sensors | Parser fixtures | No physical NVIDIA validation recorded |

Current native evidence is from CachyOS, GNOME/Wayland and Python 3.14.
The local rc19 pacman candidate has [validated migration and ownership](reviews/ARCH_NATIVE_2026-12-02.md),
[package-aware rollback protection](reviews/PACKAGE_GUARD_2026-12-02.md),
and a [standard official-Arch devtools build](reviews/ARCH_DEVTOOLS_2026-12-02.md).
The clean chroot checks packaging and offscreen behavior; it does not establish
physical compatibility with every Arch desktop or device. Official Arch repository
admission remains pending. The current candidate is not a newly published release.

See [lifecycle evidence](reviews/LIFECYCLE_2026-12-01.md) and the completed
[rc18 soak](reviews/ARCH_PACKAGE_2026-12-01.md). Short Face application trials
achieved roughly 4.5 seconds on ROM89; queues and fallback transfers can take
longer. Refresh delay is additional to transfer time, and clocks may schedule
at their visible boundaries. No fixed frame-rate guarantee is made.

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
those native/physical checks passed. Later local checks are linked above.
Hosted execution currently returns HTTP 422 (#27); newer local results do not
substitute for rerunning the complete configured hosted matrix before publication.

For a new compatibility report, provide:

- Lumi version/commit, panel model, dimensions, and firmware if available.
- Distribution, Python version, desktop, and Wayland/X11.
- Cold boot, stored image/video, face/overlay changes, suspend/resume,
  and shutdown results. Deliberate unplug/replug remains optional under the
  [current validation scope](HARDWARE_VALIDATION.md#current-scope).
- Whether playback survived opening/closing the GUI and an overnight run.
- Relevant logs, visible output, and measured update cadence.

Use `lumi doctor` to inspect dependencies and serial permissions without opening
the panel. It does not validate USB reset permissions, firmware behavior, or
successful visual output. Record those separately on hardware.

The [local rc19 interpreter pass](reviews/PYTHON_MATRIX_2026-12-02.md) runs actual
Python 3.9.25 core (524 passed, 58 expected skips) and 3.11.18 desktop (581
passed, one expected skip), using private standalone interpreters on CachyOS.
Both rebuilds match all 113 audited runtime files. This supplements Python 3.14
Arch/private checks; it does not replace the required hosted Ubuntu matrix.
