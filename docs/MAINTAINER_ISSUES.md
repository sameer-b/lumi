# Remaining issues and validation limits

The adoption roadmap and full Rust port are still in progress. These items
remain visible for the maintainer; physical and external limits are recorded
separately from software completion.

Dec 24: Actions permissions still report enabled, but dispatching `ci.yml` on
`port/native-uninstall` returns HTTP 422, "Actions has been disabled for this
repository." The focused native-uninstall audit PR targets the unprotected
`port/full-rust` development branch and is validated locally; no hosted result
or production readiness is claimed. Restore hosted dispatch and run the exact
Rust and reference-package matrices before relying on hosted CI or publishing.

Dec 6 update: after a later host reboot, the installed Python rc20 owner now
reports `ready`, connected to the ROM 89 480×480 panel. Fresh journal entries
show continuing overlay transfers and some color-transfer replies. The native
Rust client independently reads the same ready state from the existing owner;
it did not launch or replace a service. The earlier transport failure is no
longer the observed current state. Visible clock/video updates remain unverified;
these replies are not a firmware acknowledgement of visible output. Do not
repeat recovery/power actions while the owner is operating. The bounded,
private eight-hour read-only observation has now completed: 481 samples, all
ready, zero monitoring errors, elapsed 28,800.006 seconds. This observes the
installed Python owner; it does not prove visible updates or native playback.

The Dec 5 read-only native monitor completed two hours with 121 successful
status samples and zero monitoring errors. The installed owner was recovering
in 68 samples and connecting in 53; none reported ready. This confirms continued
failure after the attempted recoveries, not a responsive display. The monitor
sent no panel commands and did not start another owner.

A later guarded request disabled all four ports of the verified display-only
Terminus hub for 30 seconds, including its two unused ganged ports. Every port
flag was restored and the stable owner restarted. A three-minute read-only
follow-up had 13 successful samples: seven connecting, six recovering, none
ready. This did not recover the display. The kernel sysfs operation requests
port power changes; it does not prove that this externally powered assembly's
supply was physically removed. Do not keep repeating these requests.

| Item | Evidence / impact | Current handling | Next validation |
| --- | --- | --- | --- |
| Display unresponsive across warm reboot (2026-12-04) | During the Dec 4/5 failure, the installed Python rc20 owner remained alive but HELLO received no response and subsequent writes timed out; the display is USB-enumerated. User reports the last displayed time was 2:41 AM. Retained journal evidence starts at 14:50, already failing, so the initial failure cannot be timestamped or attributed from those logs. Failure also appears before the latest reboot. Native Rust was not installed as the production owner | Preserved private configuration/journal evidence. Graceful owner restart, wake-interface opens, targeted USB reset/re-enumeration, flow-control-disabled HELLO and one documented firmware RESTART request did not restore replies. USB tty numbers changed correctly and were rediscovered; no settings were reset. Existing service restored | Current next checks are visible output and the new ready-state observation; do not repeat power actions while ready. Earlier, the user could not perform a full shutdown/PSU-off cycle. Further isolated attempts on Dec 5 included deauthorization/reauthorization of both known children, direct bulk USB with CDC detached, endpoint halt/alternate-interface/control-line reset, a USB-accepted direct-USB firmware RESTART request, and RTC-timed deep suspend (48 seconds), including a second cycle holding only the display hub ports disabled. None restored HELLO. The root hub descriptor is 0x000a (no power switching), so an individual upstream power-cut was correctly refused. All drivers/authorization/port flags and the owner were restored; temporary RTC alarms cleared. Retest after physical power removal; do not claim a fix. See [upstream corroboration](https://github.com/mathoudebine/turing-smart-screen-python/issues/1075); its successful raw-USB workaround did not reproduce here. Generic USB enumeration does not prove a responsive panel application |
| Hosted Actions disabled (#27) | Workflow dispatch returns HTTP 422 | Local installed-artifact tests plus [actual 3.9/3.11 profiles](reviews/PYTHON_MATRIX_2026-12-02.md), recorded exact-head merge exception, protection restoration; no official new release | Restore repository Actions, rerun the configured Python matrix before publishing |
| Physical lifecycle qualification (#10) | Attended suspend visibly recovered with unchanged settings after a timeout/reset; about 22 seconds to first completed overlay. Warm reboot restored Face/media/settings with user-confirmed output; cold power-on pending; deliberate hotplug testing deferred | Preserve measured limitation and existing recovery guards; warm reboot checker completed and removed | Retain resume-delay evidence; warm reboot is distinct from cold power-on. Hotplug testing is not a release gate |
| Native startup serial reenumeration | Earlier stop/TURNOFF could leave a stale awake port during immediate restart | Negotiated handoff passed three trials and the rc15→rc16 upgrade without that error; two panel power cycles also passed | Observe cold boot and test supported hardware/firmware variants |
| Sub-five-second limit | Exact ROM89 replies qualify per frame; fallback, queues/startup may take longer | Separate queue/execution timing and eight reply traces; two sampled slow transfers had zero ACK bytes for the full reply window; compatibility fallback remains | Drop-free HCD capture corroborated one absent ACK despite successful OUT completion; notification endpoint had EPROTO errors. Physical port/cable/firmware isolation and visual runs remain |
| Blended fill opacity | Panel visibility mask does not provide general video alpha compositing | Per-widget RGBA preview plus explicit UI explanation | Establish firmware compositing capability before promising glass refraction |
| Power measurements | Controlled 2/30/30/2 interval trial observed lower owner CPU and half the subprocess launches; RSS overlapped | Report short-window process measurements with natural-value/fallback variation; no power claim | Baseline plus [controlled refresh-delay kernel trial](reviews/KERNEL_INTERVAL_2026-12-02.md) recorded; isolated idle/wall-power trials still need host control and wall-power equipment. Future software-version comparisons remain separate |
| Overlay deltas / write batching | Existing bitmap opcodes do not prove overlay support with video | Full-frame serialized transfers | Protocol evidence before implementation |
| Native package early boot | Active-seat native startup and fresh-process uucp permissions passed; the existing lingering manager has older groups | Active-seat ACLs work now; new group applies to fresh credentials | Verify native early boot after a normal manager restart/reboot, without claiming the earlier per-user boot result covers it |

Sensor freshness shipped in #42; protected cleanup in #44; local favorites/tags
and keyboard layer controls in #45. Future candidates include portable authored
categories/tags and optional organization sharing. These are backlog candidates,
not promises to expand every run. Current gallery categories still derive from
origin and expanded sensor roles. Local tags do not rewrite imported definitions.

Package-aware rollback and repair guidance shipped in rc19; see
[guard evidence](reviews/PACKAGE_GUARD_2026-12-02.md).

The [requirement-by-requirement readiness audit](reviews/READINESS_2026-12-02.md)
identifies the remaining clean-desktop, physical/power, hosted-release and Arch
acceptance gates and the concrete evidence needed to close them. Successful
local qualification does not mark the entire roadmap complete.

## Candidate text wrapper empty-buffer guard (2026-12-05)

Qualification found that harfbuzz_rs 3.0.1's glyph-slice accessors construct a
slice from a null pointer for an empty native buffer. A debug build aborts on
that unsafe precondition, even though the wrapper API is safe. The candidate
checks `GlyphBuffer::is_empty()` before either accessor; its empty-string test
passes and no new Lumi-owned unsafe code is used. The candidate remains
test-only, with explicit glyph/bitmap/mask/cache limits and ownership checks.
Keep the guard until an upstream fix is qualified; further wrapper and
mixed-direction layout qualification remain necessary before production use.
No upstream issue was posted from this session.

## Native alpha4 packaging (2026-12-05)

A fresh official Arch core/extra chroot builds and tests the pinned candidate,
including both exact renderer gates. namcap's license identifier data still
rejects the valid [Ubuntu-font-1.0 identifier](https://spdx.org/licenses/Ubuntu-font-1.0.html).
A private read-only namespace with official SPDX 3.27.0 data removes that error
without changing either system's package database or license files. Remaining
ELF/dlopen/tool dependency warnings are recorded in package qualification.
Official inclusion still needs Arch maintainer acceptance; the package is not
in official repositories, and checkpkg therefore has no repository comparator.
Host installation/upgrade and physical-device gates remain separate.
