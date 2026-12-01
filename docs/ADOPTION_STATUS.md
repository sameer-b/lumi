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

The installed local preview is **0.2.0rc14**. Its final wheel/source archive passed
**511 tests**, including staged installation/rollback; all **109 runtime resources**
match the native-tested build. Captured **7,680 frame/mask cases** across sixteen
built-ins; all **4,320 legacy cases** matched exactly. Rc13 passed 498 artifact tests.
See [final batch evidence](reviews/COMPLETION_2026-12-01.md). Tests execute against installed wheels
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
continuous visual inspection. Native installation sometimes triggers a serial
reenumeration error; the owner recovers and restores playback automatically.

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
  suspend/resume, unplug/replug, shutdown, clean cross-distribution installation,
  and physical visual validation of new timing/styling. See
  [hardware procedure](HARDWARE_VALIDATION.md).
- Controlled native performance comparisons and actual kernel wakeups remain;
  context switches and scheduled-provider reductions are not power measurements.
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
