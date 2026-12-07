# Physical validation still required

This is the handoff for [issue #10](https://github.com/sameer-b/lumi/issues/10).
Automated tests establish packet compatibility and bounded behavior. They do
not establish visible output, lower safe settle times, or a successful physical
soak. Do not reboot, suspend, unplug or replace the active installation on an
unattended maintainer's machine to manufacture evidence.

## Latest owner state (2026-12-06)

The installed Python rc20 owner reports ready after a later host reboot, with
ROM 89 and a 480×480 panel. Continuing overlay transfers and some color replies
appear in the journal. A native client reads the existing owner's ready state
without launching another owner. This supersedes the earlier connecting/
recovering-only observations for current transport state, while leaving the
cause and visible-output recovery unproven. Do not interrupt the operating
owner to repeat the prior recovery sequence. The bounded eight-hour
read-only observation completed with 481 ready samples and zero monitoring
errors over 28,800.006 seconds. This is completed existing-owner protocol/status
observation; visible playback and native production-owner qualification remain
unverified.

## Current scope

At the maintainer's request, deliberate unplug/replug testing is deferred and
is not a release or Arch-package acceptance gate. Hotplug recovery remains
untested; this does not establish USB reply reliability. Earlier reports and
the frozen package candidate may list reconnect tests; those are optional under
this scope. Keep cold boot, suspend/resume, shutdown and ordinary visual/device
access checks. Reconnecting a device when needed to apply an administrator's
permission changes is separate from requiring a hotplug recovery test.

## Record a comparable session

Install the numbered preview through its staged installer. Record release
commit/version, distribution, desktop/session type, panel model/dimensions,
firmware, selected Face/options, media, fonts and dependencies. Save diagnostics
with `lumi doctor --desktop --json`; inspect it for personal paths before sharing.

With the panel operating normally, record read-only samples:

```bash
lumi soak --output lumi-soak.jsonl --duration 28800 --interval 60 \
  --label 'COMMIT; PANEL/FIRMWARE; DISTRO/DESKTOP; FACE/OPTIONS; MEDIA'
```

The recorder requests only performance reports from an already running owner.
It never starts a service, touches serial, changes configuration or applies a
Face. Reports include current owner state, Face ID, last error and whether
media is selected, alongside cumulative stage/counter/resource snapshots.
The JSONL file is created exclusively with mode 0600, flushed after each record,
and capped at 64 MiB. Runs are capped at 24 hours. A failed/timed-out read stops
the recorder, writes an incomplete summary, and avoids piling requests behind
an accepted long transfer. Keep the partial file, inspect the service log, and
start a new evidence file after recovery. Ctrl-C also leaves partial records.

Since 0.2.0rc2 reports bypass the device queue and remain available during
transfers. Earlier previews queue reports and can exhaust the recorder timeout.
The recorder itself adds occasional API wakeups and owner work. Compare equal
sampling intervals. Diff CPU seconds, counters and stage totals only within one
owner lifetime: check PID and increasing owner elapsed time. Record any resets
separately. RSS/HWM are process measurements, including native libraries;
context switches and `service.loop_iterations` are not kernel-wakeup counts.
Measure kernel scheduler/USB wakeups separately with appropriate host profiling
permissions and record the tool, scope, duration and overhead. Do not substitute
an offline benchmark or context-switch count for that measurement.

Visually check output while media plays, opening/closing the GUI, rapidly
choosing Faces, changing MHz/GHz, hiding tabs, and recovering from interrupted
transfers. Record observed interruption duration, missed/incorrect frames,
reconnects and failures. Separately test clean native installation, menus/taskbar,
upgrade/rollback/uninstall, cold boot, suspend/resume and shutdown
when the host is available for disruptive testing. Attach evidence to issue #10.

## Protocol investigation and conservative fallback

The original conservative overlay transport sends color command `0xCA`, 921,600 BGRA bytes,
mask command `0xD0`, then run-mask bytes and terminator. Configured reply windows
remain 2.0, 2.0, 0.3 and 3.0 seconds. Instrumented drain windows include deliberate
settling; early success text alone does not prove the pixels are visible.
Existing physical observations found that short gaps can acknowledge success
while leaving the overlay hidden.

The vendored `lcd_comm_rev_c.py` also implements rectangular bitmap updates
(`0xCC`), but those belong to the direct bitmap path. Their presence does not
prove that media-composited `0xCA`/`0xD0` overlays accept partial color/mask deltas,
or that a rectangular write preserves video playback. No overlay delta protocol
or compatible firmware negotiation is established here. Keep full frames and
conservative waits until measured on the target firmware.

The remaining experiment should capture timestamped raw replies and visible
output together, first at current settings. Replay captured byte fragmentation,
coalescing, malformed text and error replies against an offline parser before
letting parsed acknowledgments end waits. Separate required settle time from
reply deadlines, change one parameter at a time, and use frame counters/video
recordings to detect acknowledged-but-hidden updates. Compare helper write
batch sizes with identical payloads/order, output flushing, latency, CPU, failures
and an overnight soak. Establish firmware behavior before trying deltas; retain
a selectable full-frame fallback. Do not infer completion from packet mocks.

Reply draining now uses monotonic time, at most 64 KiB, and an absolute extension
limit of one second beyond the requested window. Continuous noisy firmware
raises a transport error so the owner closes/reconnects instead of hanging or
sending an overlay recovery frame into an unsettled stream. These are failure
bounds; ordinary wait windows and the 300 ms quiet tail are retained. This is
not a measured transfer-speed optimization.

The ROM89 reply-aware profile in rc12 retains the pre-data settle and exact
packet stream, with guarded shorter later waits. The completed measurement is
in [APPLY_LATENCY_2026-12-01.md](reviews/APPLY_LATENCY_2026-12-01.md). Its 18/18
sub-five-second API run is distinct from the remaining physical visual checks.

## rc18 USB trace and extended soak

The [drop-free native USB trace](reviews/USB_TRACE_RC18_2026-12-01.md) corroborates
one missing host-controller ACK after all color bulk-OUT data completed, and
separately records errors on the notification endpoint. Read-only capture tools
and a measured phase figure are provided. No shorter USB guards were enabled.
The new eight-hour rc18 application observation runs independently of this chat;
its automatic local report distinguishes incomplete/restarted/failed runs from
completed runs without recorded application failures. Physical visual/lifecycle
and kernel-fault qualification remain separate.
