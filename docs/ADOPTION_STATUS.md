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

The installed local preview is **0.2.0rc18**. Its final artifacts passed **555
desktop tests**; core-only **498 passed with 57 optional skips**. All **112 runtime
resources** match the audited wheel. Cleanup removed seventeen inactive builds,
reducing the versions directory from about 14G to 2.3G; current/rollback and one
extra remain. See [organization evidence](reviews/ORGANIZATION_2026-12-01.md).
The preceding [reliability evidence](reviews/RELIABILITY_2026-12-01.md) records
native handoffs, panel cycles and controlled interval measurements. Tests execute against installed wheels
outside the checkout, including real isolated staged upgrade/rollback checks.
Python 3.9 AST, pinned Ruff correctness and Bandit medium/high checks are repeatable
through `tools/static_audit.py`. Offscreen captures are distinct from physical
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
playback and settings without initial wake errors. Cold boot and physical
suspend remains a separate check; deliberate unplug testing is now deferred.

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

- [#10 physical validation](https://github.com/sameer-b/lumi/issues/10): cold boot,
  suspend/resume, shutdown, clean cross-distribution installation,
  and physical visual validation of new timing/styling. See
  [hardware procedure](HARDWARE_VALIDATION.md).
- The controlled ABBA interval comparison is complete: two equal windows per
  setting observed 0.982% vs 0.378% owner CPU and 32 vs 16 sensor subprocesses at
  2 vs 30 seconds. RSS overlapped. Actual kernel wakeups and idle/wall-power trials
  remain; these process measurements are not power measurements.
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

A separate eight-hour rc18 application soak started December 1 at 14:02 PST,
with a read-only local report scheduled around 22:06 PST. It was **still running
when this record was committed**; no eight-hour completion is claimed here.
The service and report paths in the trace document identify the authoritative
results. Physical visual/lifecycle and hosted-execution gates remain open.

Deliberate unplug/replug testing is now deferred at the maintainer's request,
without a hotplug qualification claim. It does not block release or Arch adoption;
other physical and hosted-execution checks remain open.
