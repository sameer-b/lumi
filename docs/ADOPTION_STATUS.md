# Autonomous adoption status — December 2026

The fork's software adoption milestones and the current requested feature batch
are implemented. Physical lifecycle validation and hosted publication remain
open; this is not a stable-hardware qualification claim. The maintainer authorized
audit PRs, automatic merges and staged native installs with rollback.

## Implemented

| Audit PRs | Result |
| --- | --- |
| #1–#9 | Diagnostics/CI, one persistent owner/API, staged install/rollback, atomic settings, local Faces, setup and performance instrumentation |
| #11–#16 | Governance, bounded previews/conversion caches, durable upload inputs, shared asynchronous sensors and clock-boundary scheduling |
| #17–#22 | Portable attributed assets, resource recovery, declarative layouts/editor, verified opt-in community gallery, preview automation and hardware handoff |
| #23–#34 | Native monitoring/install fixes, completed soak record, text-only backings, fastest-core frequency, curated OFL fonts, Glass/RGB collections and AM/PM |
| #35 | Resource persistence/validation fixes and bounded text-tile cache with exact pixel evidence |
| #36 | Queued/applying/error/retry feedback, Save / Save and apply / overwrite with stale-draft conflict protection |
| #37 | Measured ROM89 reply-aware application below five seconds, with per-frame conservative fallback |
| #38 | Independent widget backgrounds/borders/spacing, durable application timestamps, refresh delay, hidden-preview savings and static checks |
| #39 | Seven colorful/maximalist/minimalist Faces, gallery search/filters and keyboard discovery |
| #41 | Negotiated display-preserving installer handoff and separate Face queue/execution timing |
| #42 | Opt-in live sensor ages, delayed/missing indicators and bounded diagnostic polling |
| #44 | Protected installation cleanup and bounded ACK/fallback diagnostics |
| #45 | Local favorites/tags and editor keyboard nudging/reordering/undo |

The active installation is the local native **0.2.0rc20-1** pacman candidate.
Pacman reports 290 files with zero alterations. The rc19
[guard qualification](reviews/PACKAGE_GUARD_2026-12-02.md) records 581
desktop/archive tests plus the separately passing private-installer smoke, 524
core tests with 58 expected skips, actual package-owned refusals and native
upgrade/downgrade/re-upgrade. The original [native migration](reviews/ARCH_NATIVE_2026-12-02.md)
retained its environments/settings for rollback; they are not active. Earlier
cleanup reduced those environments from about 14G to 2.3G. See the historical
[organization evidence](reviews/ORGANIZATION_2026-12-01.md).
The preceding [reliability evidence](reviews/RELIABILITY_2026-12-01.md) records
native handoffs, panel cycles and controlled interval measurements. Tests execute against installed wheels
outside the checkout, including real isolated staged upgrade/rollback checks.
Python 3.9 AST, pinned Ruff correctness and Bandit medium/high checks are repeatable
through the historical `tools/static_audit.py` at the stable Python revision.
The Rust port replaces this with `cargo run --locked -p lumi-build-tools -- check`;
see [port status](RUST_PORT_STATUS.md) for its separate qualification. Offscreen captures are distinct from physical
panel observations.

## Native evidence

Qualified previews rc1 and rc2 were published with checksums and provenance;
[rc2 native evidence](releases/NATIVE_VALIDATION.md) includes user-confirmed
MHz/GHz/Focus Clock display with continued video playback. The unused original
installation was removed after launcher/process checks. Later local preview
upgrades preserve settings/media and retain a rollback environment. Existing
GUI drafts are kept; reopen the app to load new controls.

The [eight-hour observation](releases/SOAK_2026-11-30.md) completed with 481 samples,
no recorded failure deltas, one owner, 0.898% average CPU and 74.18–97.14 MiB RSS
(final 85.70 MiB). This mixed workload is not a controlled power comparison or
continuous visual inspection. Earlier upgrades powered off the panel before reopening its stale USB port.
The negotiated handoff passed three native trials without that error; the actual
rc15→rc16 installer handoff also passed. Two explicit panel power cycles restored
playback and settings without initial wake errors. Attended suspend and warm reboot are now recorded below; cold power-on remains
a separate check, and deliberate unplug testing is deferred.

[PR #37 latency evidence](reviews/APPLY_LATENCY_2026-12-01.md): 18/18 requests below
five seconds, median 4.501 s, maximum 4.578 s. Rc13 follow-up: three requests
4.42–4.52 s, playback active and original frozen settings restored. Fallback
frames, queues and reconnects can take longer. The final rc14 five-minute observation recorded 31 samples, one ready owner with
media playing throughout, 39 sent frames and no new failure deltas. RSS stayed
100.42–100.49 MiB; this mixed workload is not an idle-power comparison.
No protocol packet/chunk change
or overlay-delta claim was made. The rc14 pass across sixteen built-ins completed
with playback active: median 4.539 s, 14/16 complete requests below five seconds,
maximum 9.147 s including concurrent foreground queue work. A later snapshot
recorded an 8.050 s operation with conservative fallbacks present; the target is
conditional, not a hard deadline.

## Open evidence and external issues

- [#10 physical validation](https://github.com/sameer-b/lumi/issues/10): cold power-on,
  remaining device variants, cross-distribution installation and physical visual
  validation of new timing/styling. Attended suspend and warm reboot are recorded
  below, including the measured recovery delay. See
  [hardware procedure](HARDWARE_VALIDATION.md).
- The controlled ABBA interval comparison is complete: two equal windows per
  setting observed 0.982% vs 0.378% owner CPU and 32 vs 16 sensor subprocesses at
  2 vs 30 seconds. RSS overlapped. A kernel wakeup baseline and controlled refresh-delay trial are now recorded
  below; isolated idle/wall-power trials remain; these process measurements are not power measurements.
- [#27 hosted Actions](https://github.com/sameer-b/lumi/issues/27): GitHub returns
  HTTP 422, “Actions has been disabled for this repository.” Required Python
  3.9 core / 3.11 and 3.14 desktop checks remain configured. Under explicit
  standing authorization, tested local changes use a recorded administrator
  exception; administrator enforcement is restored and the complete protection
  configuration compared afterward. No hosted status is fabricated. No later
  official release is published while hosted checks remain unavailable.
- Firmware support for overlay deltas/write batching is unproven. Real-time
  blur/refraction of video and hardware RGB-controller animation are outside the
  static Face compositor.

The [execution checklist](EXECUTION_CHECKLIST.md) records the current batch and
selected missing features. Deferred items are documented work, not silent
completion claims. Resume by inspecting the checkout and latest audit evidence.

## rc18 trace and extended observation

A [180-second native usbmon capture](reviews/USB_TRACE_RC18_2026-12-01.md) completed
without drops. One of 21 complete cycles had no bulk-IN ACK while all outgoing
color data completed; notification endpoint errors were also observed. This
narrows the fault below the application reader without establishing a firmware,
controller or physical-link cause. No transfer guards were shortened.

The separate rc18 eight-hour soak completed with 481 samples, one owner, no read
errors or stage-failure deltas, 1.485% one-core CPU and RSS 55.42–58.81 MiB.
Its 626 timing fallbacks remain visible; see the
[completed result](reviews/ARCH_PACKAGE_2026-12-01.md). Attended suspend recovery
and warm reboot are now [recorded](reviews/LIFECYCLE_2026-12-01.md), including
user-confirmed output. Suspend required a timeout/reset and roughly 22 seconds
to its first completed overlay. Cold power-on remains distinct.

[Kernel and permission evidence](reviews/KERNEL_ACTIVITY_2026-12-02.md) adds
actual scheduler wakeup/CPU-idle counters and scoped CPU-package energy. It
makes no wall-power or controlled-improvement claim. Hosted execution, Arch
maintainer adoption and the native-package follow-ups remain open.

Deliberate unplug/replug testing is now deferred at the maintainer's request,
without a hotplug qualification claim. It does not block release or Arch adoption;
other physical and hosted-execution checks remain open.

The standard [Arch devtools pass](reviews/ARCH_DEVTOOLS_2026-12-02.md) now builds
rc19 in official core/extra chroots: 581 tests pass, with the expected private
installer skip. Its entire payload matches the installed candidate. All 12 font
binaries/full notices match pinned upstream sources and all 21 procedural images
regenerate exactly. The maintainer confirmed native package video/overlays again.
Fresh-credential native early boot, remaining identities, hosted execution and
Arch maintainer adoption remain open.

The [native kernel interval comparison](reviews/KERNEL_INTERVAL_2026-12-02.md)
now records actual target-task wakeups across four 120-second windows, with the
same owner, Face and media. All settings hashes were restored and no stage-failure
deltas occurred. This measures an existing interval choice, not a new software
version or wall power; the receipt retains whole-host counters separately.

Actual [Python 3.9/3.11 qualification](reviews/PYTHON_MATRIX_2026-12-02.md)
now supplements minimum-version AST checks: 524 core tests and 581 desktop tests
pass on isolated interpreters, with expected skips. Rebuilt runtime files match
the audited rc19 wheel, and pinned static/artifact audits pass. Hosted execution
and its clean Ubuntu runner coverage remain open.

The consolidated [readiness audit](reviews/READINESS_2026-12-02.md) checks each
named requirement against current source, artifacts and runtime state. The
software batch is delivered, but the complete roadmap remains open at hosted
publication, remaining physical/power qualification and official Arch adoption.
No new disruptive test or external maintainer outreach is scheduled.

## Personalized fresh-install defaults and private restore (December 2)

The rc20 change captures the current Face and brightness as first-install
defaults, while existing configuration remains authoritative on upgrade. The
selected video and settings are kept in a separate private backup, never in
public source or the package. A 72-file archive passed a fresh-home restore
rehearsal with payload hashes checked and the video path relocated. Python
3.9/3.11 qualification, static checks, and a clean official Arch chroot build
pass. The native rc20 installation preserved settings and restored the running
Face/video. See
[default setup and restore evidence](reviews/DEFAULT_SETUP_2026-12-02.md).
