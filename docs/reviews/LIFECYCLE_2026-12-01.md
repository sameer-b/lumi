# Attended lifecycle validation — December 1, 2026

## Suspend/resume

The maintainer authorized reboot and suspend/resume testing and confirmed after
waking: **“Yes, video and overlays look correct.”** Deliberate unplug/replug
testing remains deferred under the current project scope.

Before interruption, settings were backed up and content hashes recorded. A
read-only user service sampled the existing owner's performance API every five
seconds. An RTC alarm was armed for 45 seconds, then normal systemd suspend was
requested. The observed BOOTTIME-minus-MONOTONIC increase was **10.966 seconds**:
the host resumed earlier than the alarm interval. This establishes an actual
suspend interval, not a 45-second sleep claim. Boot ID remained unchanged.

At 23:31:39 PST the first post-wake sample still reported ready; the owner then
reported a write timeout, entered recovery and reset the unresponsive USB
connection. Playback restoration was logged at 23:31:55; at 23:32:00 telemetry
again reported the original Face and media playing. The first completed overlay
was logged at 23:32:01. Two advancing overlay-frame samples were recorded by
23:32:15. The owner PID stayed **588498**, and all monitored settings/assets
retained their hashes. The user subsequently confirmed correct visible output.

The evidence therefore shows **automatic, visually confirmed recovery**, with
about 16 seconds to the playback log and 22 seconds to the first completed
overlay after the first post-wake observation. It is not interruption-free
resume. Four application stage counters increased by one from the same failed
transfer (`overlay.tick`, `overlay.transfer`, `service.tick`,
`usb.overlay.color_write`). The conservative automated verdict remains
`needs_review`; the user observation does not erase the timeout. Investigate
resume latency without reducing unproven transport guards.

## Reboot check prepared, not yet qualified

A separate one-shot user unit, `lumi-lifecycle-bootcheck.service`, is enabled for
the authorized reboot. It uses the pinned rc18 environment and waits for an
actual boot-ID change, the same selected Face, media playing, three consecutive
ready samples, two advancing overlay frames and unchanged settings hashes. It
records any application-stage failures and self-disables after writing its
result. A preflight baseline invocation through the user service manager passed.

The existing Lumi service is enabled, user lingering is enabled and the root
filesystem is accessible without a disk-unlock prompt. This does not establish
desktop auto-login or visual correctness after reboot. A warm reboot also does
not qualify a cold power-on. Do not mark reboot complete until its new result
and boot identity are inspected.

Private settings backup, baseline snapshots, raw samples, owner log and probe
are retained under
`~/.local/state/lumi/validation/lifecycle-20261202T073011Z/`.
The automatic reboot report will be `boot-result.json` in that directory. The
probe reads the owner API; it does not repair configuration or restart Lumi to
manufacture a successful result. The PC reboot is scheduled separately after
the preparation is saved.
