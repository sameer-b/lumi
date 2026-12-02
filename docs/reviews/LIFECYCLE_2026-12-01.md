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

## Warm reboot — completed and visually confirmed

The scheduled reboot occurred. Kernel boot identity changed, and enabled
`lumi.service` started automatically as PID **1165**. The independent checker
began at boot uptime 15.3 seconds, before the control socket existed. At uptime
25.3 seconds it observed the same Face and media playing; two completed overlay
frames were observed by uptime 40.3 seconds. These are sampled upper bounds,
not precise first-pixel timings. No application-stage failures were recorded,
and all monitored settings/assets retained their hashes.

The maintainer then confirmed: **“Yes, video and overlays look correct.”** The
result therefore includes both startup telemetry and a human visual observation.
The transient initial unavailable socket is expected while the service starts;
it is retained in the samples. The checker did not start or repair Lumi to
manufacture readiness. Its unit disabled itself after writing the result, and
its archived, inactive unit file was subsequently removed.

The host now runs kernel `7.3.6-3-cachyos`; the earlier usbmon investigation used
`7.3.6-1-cachyos`. This warm reboot does not qualify cold power-on or other
hardware/firmware combinations. The suspend write-timeout limitation above
remains open.

Private settings backup, baseline snapshots, raw samples, owner log, probe and
`boot-result.json` are retained under
`~/.local/state/lumi/validation/lifecycle-20261202T073011Z/`.
