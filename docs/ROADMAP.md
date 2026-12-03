# Community fork roadmap

The goal is a dependable Linux display app: install, choose a face, and keep it
running. Reliability is a release requirement. Milestones describe scope and
acceptance criteria rather than promised dates.

## 1. Maintained baseline — in progress

- [x] Preserve configurable sensor overlays and USB recovery fixes.
- [x] Add CPU frequency unit selection.
- [x] Add read-only diagnostics and installation prerequisite checks.
- [x] Add a CI definition covering core, desktop, wheels, and source archives.
- [x] Document contribution expectations, compatibility, and release checks.
- [x] Run the new workflow on the fork: Python 3.9 core and 3.11/3.14 desktop passed
  in [the initial adoption run](https://github.com/sameer-b/lumi/actions/runs/46322908396).
- [x] Review and promote the adoption branch to the fork's default branch (PR #1).
- [x] Enable issues on the fork.
- [x] Configure required Python 3.9 core and Python 3.11/3.14 desktop checks on
  master, including administrators; PRs can merge automatically without human approval.
- [ ] Verify clean installation on the first supported distribution.
- [x] Publish [0.2.0rc1](https://github.com/sameer-b/lumi/releases/tag/v0.2.0rc1)
  as a qualified preview with artifacts, checksums, provenance and explicit
  limitations; [fresh-download verification](releases/0.2.0rc1-evidence.md) passed.
  The monitoring fix is published in 0.2.0rc2 with [native validation](releases/NATIVE_VALIDATION.md).

Exit criterion: a user on the documented supported setup installs a release
and uses media and sensors without editing source code.

## 2. Installation and device service — in progress

- [x] Stage upgrades in separate environments and provide rollback, including legacy venv migration and interrupted-activation recovery.
- [x] Add a desktop launcher and clear first-run setup with background diagnostics.
- [x] Extract operations from GUI code into a Qt-independent panel session.
- [x] Define a versioned local API and a single device-operation queue.
- [x] Give one background service exclusive ownership of the serial connection.
- [x] Route GUI and CLI through that service; keep shutdown power-off explicit.
- [x] Model connection/recovery states and retain existing USB identity discovery.
- [ ] Physically verify continuity, suspend/resume, recovery, and shutdown with the new owner.
- [x] Make configuration saves atomic, versioned, and migration-tested, with legacy-compatible brightness/history formats and corruption recovery.

Exit criterion: opening/closing the GUI does not interrupt playback or overlays;
disconnects recover predictably without competing device owners.

## 3. Faces and sharing — software implemented

The proposed full Rust rewrite is a separate migration, not a prerequisite for
Face improvements. See the [Rust port plan](RUST_PORT_PLAN.md) for the parity
inventory, sequence, risks and release gates.

- [x] Define a versioned declarative JSON overlay face with metadata, compatibility,
  sensor roles, and generated sample previews.
- [x] Add bundled static image/font assets with bounded decoding, path validation,
  attribution, and round-trip sharing; device video stays in Media.
- [x] Separate definitions from local accent/unit overrides and sensor mappings.
- [x] Validate JSON imports and resource limits; fall back for missing sensors.
- [x] Ship a local gallery of useful faces and immediate local previews.
- [x] Replace obsolete pending GUI face selections without overlapping transfers.
- [x] Bound and cache generated gallery thumbnails/sample previews by content.
- [x] Cache media conversions by content/recipe with bounded disk use and active
  consumer leases; reuse known uploads only within the current owner connection.
- [x] Prepare replacements before sending; attempt previous-overlay restoration on
  non-transport failure and retain active definitions across restart.
- [x] Add GUI/CLI JSON import/export.
- [x] Add duplicate, reset, and restore-default actions through GUI and CLI.
- [x] Add a visual editor with snapping, reusable groups, palettes, literal
  variables, bounded undo/redo, and validated save-copy/application.
- [x] Add an opt-in curated community catalog with immutable revision downloads,
  verified imports, bounded offline caching, and repository contributions.

- [x] Save/overwrite user Faces in place, with conflict protection and Save and apply.
- [x] Show queued/applying/retry feedback and persist successful application timestamps.
- [x] Support independent text backgrounds, borders and spacing, curated fonts,
  AM/PM and frequency units, configurable refresh delay, offline collections and search.

Exit criterion: select, customize, export, and import a face without code edits.
Show physical transfer progress honestly; instant preview is distinct from panel
application. Imported faces must not execute arbitrary code.

## 4. Performance and resource use

- [x] Instrument sensor polling, render/encode, helper writes, reply waits, queue
  delays, and operation/tick latency; expose bounded owner reports and offline benchmarks.
- [x] Record an initial synthetic Face CPU/memory/rendering baseline.
- [x] Reuse each frame's encoded mask for budget validation and transfer;
  measure the improvement and verify unchanged wire packets.
- [x] Vectorize mask run detection and compare against the reference encoder
  across exhaustive, randomized, capped, and full-panel inputs.
- [x] Record an [eight-hour physical-session baseline](releases/SOAK_2026-11-30.md)
  for CPU/RSS/subprocesses and owner/transfer failures; mixed-workload observations,
  not a controlled before/after comparison.
- [x] Run a controlled ABBA refresh-interval comparison with the same frozen Face/media; report owner CPU/RSS, provider and frame counts separately.
- [x] Measure kernel scheduler wakeups for captured owner tasks and CPU idle exits, with explicit thread and host-workload scope; see [native evidence](reviews/KERNEL_ACTIVITY_2026-12-02.md).
- [x] Compare actual owner-task kernel wakeups at 2/30/30/2-second refresh delays with frozen Face/media; see [ABBA evidence](reviews/KERNEL_INTERVAL_2026-12-02.md).
- [ ] Measure controlled idle/wall-power behavior; CPU-package energy alone does not establish wall power.
- [x] Share owner/preview metric snapshots; poll needed native providers in one
  background sampler at independent intervals with expiring preview demand.
- [x] Filter overlay polling to providers needed by the active layout.
- [x] Pause hidden GUI previews and defer media decoding/listing and sensor discovery.
- [x] Schedule digital clocks/dates at visible boundaries and catch wall-clock
  jumps and transfers crossing a boundary.
- [x] Bound conversion/thumbnail caches and retain bounded sensor history.
- [x] Cache cropped static text/plate tiles with byte/entry limits and preserve
  draw order; bound and invalidate the legacy decoded-image cache.
- [x] Generate periodic frames only when the owner is ready, without a periodic
  frame backlog; retain only the latest pending GUI Face and serialize transfers.
- [x] Measure and separate reply deadlines from settle guards on the supported ROM89 profile (PR #37).
- [x] Parse exact ROM89 color replies with per-frame conservative fallback (PR #37).
- [ ] Establish firmware support before experimenting with write batching or overlay deltas.
- [ ] Keep conservative fallbacks and prove improvements with hardware soak tests.

Baseline observed during adoption: synthetic sensor rendering/BGRA/mask took
about 9.5 ms combined on the development machine; each overlay uses 921,600
color bytes and at least 7.3 seconds of configured reply waits, plus the refresh
delay and transfer time. This is a starting observation, not a cross-device
benchmark or a promise that the waits can safely be removed.

Exit criterion: measured reductions in latency and resource use with no increase
in visual failures, reconnects, or stalled transfers.

Current ROM89 evidence: eighteen full Face requests completed in 4.50 s median,
4.58 s maximum in PR #37; rc13's three follow-up requests took 4.42–4.52 s.
Unknown/missing replies use full conservative windows and may exceed five seconds;
queueing, reconnects and startup also fall outside that target. A complete ACK is
not an independent visual acknowledgment. Attended warm reboot and suspend recovery are now recorded; cold power-on and
the resume recovery delay remain open. Kernel wakeup counts are measured, while
the controlled refresh-delay comparison is now recorded. Isolated idle/wall-power
and future software-version comparisons remain open. See
[execution checklist](EXECUTION_CHECKLIST.md) and [adoption status](ADOPTION_STATUS.md).
