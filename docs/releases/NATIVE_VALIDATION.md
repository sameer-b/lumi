# Native installation and physical validation — 2026-11-30

This follow-up was explicitly authorized after the 0.2.0rc1 publication and
isolated verification. It changes the live installation; the earlier release
verification correctly describes its own unchanged-host scope.

## Host and panel

- CachyOS (Arch family), Wayland session, kernel 7.3.6-1-cachyos.
- Python 3.14.10, PySide6 6.12.0, Pillow 13.0.0, NumPy 2.5.5.
- Rev C round 480×480 panel, reported `SubRevision.REV_2INCH`, ROM 89.
- Existing stored video and original custom sensor overlay; brightness 30.

## Observed results

The published 0.2.0rc1 source archive was staged and activated through the real
installer. Prerequisite, dependency/import and desktop diagnostics passed before
activation. Installed udev rules already matched and linger was already enabled;
no privilege prompt or root change was needed. The existing enabled service unit
was updated, including its five-minute stop budget. The legacy environment was
retained for rollback, and configuration/unit backups were saved privately.

One initial USB input/output error occurred as the old daemon powered down and
the new owner opened the panel. Automatic recovery woke the dormant interface,
reopened the panel and confirmed playback of the previously selected video.
The new control API became available and diagnostics passed. This was an
observed recovery, not an error-free startup or an uninterrupted upgrade claim.

The actual native Wayland GUI opened and closed, and editor move/undo completed.
The managed desktop entry also launched successfully through `gio launch` and
closed cleanly. Before/after pings retained the same owner PID (250013), and the
same media selection remained. Native captures were inspected. Qt emitted
nonfatal portal/text-input warnings; no application failure was observed. Actual
menu search/taskbar grouping and a clean-distribution install remain unverified.

On request, a physical sequence was repeated, leaving each Face visible for
about 15 seconds: Telemetry in MHz, Telemetry in GHz, then the imported verified
community Focus Clock. The owner reported ready and retained the selected video
throughout. **The user visually confirmed: “Yes, all looked correct”**, specifically
answering whether those Faces appeared while the video continued. Original
sensor styling/layout and media selection were restored afterward. This confirms
that scoped visual test, not every lifecycle or firmware scenario.

## Monitoring correction

Live operation exposed a design conflict: 0.2.0rc1 queues performance requests
behind normal full-overlay transfers, which can exceed the soak recorder's
five-second timeout. PR #24 fixes performance snapshots through the thread-safe
read-only handler while retaining serial command exclusivity. Its regression
holds a simulated upload active while a half-second client reads a snapshot,
and checks that no monitoring request enters the device queue. All 371 desktop
tests passed locally (the optional real-install test is run separately in CI).
The corrected preview is 0.2.0rc2; the long recording uses that version.

## Short resource observations

Ten-second samples with the original sensor layout recorded approximately:

| Observation | Legacy owner | 0.2.0rc1 after Face/editor testing |
| --- | ---: | ---: |
| CPU as percent of one core | 0.90% | 0.60% |
| RSS at end | 43.4 MiB | 86.0 MiB |

These short samples have different sensor readings, host load, cache state and
owner lifetimes. They are not a controlled improvement claim. The higher warm
RSS is recorded rather than hidden; the long recording must establish its trend.
psutil context switches are not kernel-wakeup measurements, and main-thread
counts cannot be compared across the old/new thread architecture as a process
wakeup baseline. Kernel wakeup counters were unavailable in the inspected proc
scheduler fields and a profiling tool was not installed; that check stays open.

## Still required

Complete and inspect the eight-hour recording, then collect actual native
clean-install/menu/taskbar and disruptive lifecycle results. Cold boot,
suspend/resume, unplug/replug and shutdown were not exercised on this active
host. Safe lower settle times, parsed replies, batching and firmware-overlay
deltas remain separate physical experiments. Issue #10 tracks the open checks.

## Corrected preview and installed-artifact verification

[0.2.0rc2](https://github.com/sameer-b/lumi/releases/tag/v0.2.0rc2) was tagged at
`ae0bcc646342a41c97561c6e24048732d945737b` after master checks passed. All three
exact-tag profiles and publication audits passed in
[the release workflow](https://github.com/sameer-b/lumi/actions/runs/46473135677).

Fresh downloads passed SHA256SUMS verification and were installed outside the
checkout. All **372 source-archive tests passed in 28.56 seconds**, including the
real isolated staged-install/rollback smoke, and `pip check` passed.

| Artifact | Bytes | SHA-256 |
| --- | ---: | --- |
| `lumi-0.2.0rc2-py3-none-any.whl` | 168235 | `d312e4b1086807acbdc22a2363e656ade7e4b2085890a3c6953d14c038ff4661` |
| `lumi-0.2.0rc2.tar.gz` | 737915 | `194c2625be9e6bb7aca862f699d81bccefad8985b89b2bce36f82725f9d4bfb1` |

The downloaded source was then staged and activated on the live host. The
previous 0.2.0rc1 environment remains the rollback target, with the older legacy
environment also retained on disk. The same startup USB error/recovery pattern
occurred; the panel returned ready with the original media and sensor layout.
Diagnostics passed with the control API available. API pings report 0.2.0rc2 and
new owner PID 252260; systemd reported no automatic process restarts.

On the live 0.2.0rc2 panel, ten half-second-timeout performance reads completed
while a Face transfer was pending. Maximum observed response time was about
3.10 ms, and the original sensor layout/media selection were restored. This
validates the monitoring-path correction during actual device work, not a claim
that panel transfer latency itself was reduced.

## Eight-hour recording and original-version removal

The eight-hour read-only recorder started at **2026-11-30 17:31 UTC** in a
transient user service, with private samples and automatic end-of-run summary.
It samples every 60 seconds, uses the corrected 0.2.0rc2 owner, and preserves
partial evidence on failure. Recording was active when this handoff was written;
completion and long-run resource/failure results remain pending. Its expected
finish is around 17:31 Pacific that day. Do not mark the soak complete merely
because the service started.

The maintainer then explicitly authorized uninstalling the original version.
After verifying that no current/rollback launcher or running process referenced
it, the obsolete legacy environment was removed (about 777 MB). Current 0.2.0rc2,
maintained 0.2.0rc1 rollback, settings and stored media remain. The owner PID did
not change during removal, both owner/recorder services remained active, and
desktop diagnostics passed. No root changes or privilege prompt were needed.

## Completed follow-up

The recorder finished at 17:31 Pacific, the 17:33 postcheck passed with 481
samples and no recorded failures, and the gated 17:35 background-feature update
installed the tested rc3 build. The new service is ready with media playing and
rc2 retained as rollback. See [the complete measurements and limits](SOAK_2026-11-30.md).
Earlier pending/current-version statements above describe their original stages.
