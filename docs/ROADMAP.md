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
- [ ] Configure required checks on the default branch.
- [ ] Verify clean installation on the first supported distribution.
- [ ] Publish a numbered release with artifacts and known limitations.

Exit criterion: a user on the documented supported setup installs a release
and uses media and sensors without editing source code.

## 2. Installation and device service — in progress

- [x] Stage upgrades in separate environments and provide rollback, including legacy venv migration and interrupted-activation recovery.
- [ ] Add a desktop launcher and clear first-run setup.
- [x] Extract operations from GUI code into a Qt-independent panel session.
- [x] Define a versioned local API and a single device-operation queue.
- [x] Give one background service exclusive ownership of the serial connection.
- [x] Route GUI and CLI through that service; keep shutdown power-off explicit.
- [x] Model connection/recovery states and retain existing USB identity discovery.
- [ ] Physically verify continuity, suspend/resume, recovery, and shutdown with the new owner.
- [x] Make configuration saves atomic, versioned, and migration-tested, with legacy-compatible brightness/history formats and corruption recovery.

Exit criterion: opening/closing the GUI does not interrupt playback or overlays;
disconnects recover predictably without competing device owners.

## 3. Faces and sharing

- [ ] Define a versioned, declarative face bundle with layout, assets, previews,
  author/license metadata, compatibility, and sensor roles.
- [ ] Separate face definitions from local user overrides and sensor mappings.
- [ ] Validate imports, paths, resource limits, and missing capabilities.
- [ ] Ship a local gallery of useful faces and immediate local previews.
- [ ] Cache conversions/uploads and replace obsolete pending face selections.
- [ ] Prepare a replacement before applying it; preserve the current face until ready.
- [ ] Add import/export, duplicate, reset, and restore-default actions.
- [ ] Add a visual editor with snapping, reusable groups, palettes, and variables.
- [ ] Add a community catalog after local sharing is reliable.

Exit criterion: select, customize, export, and import a face without code edits.
Show physical transfer progress honestly; instant preview is distinct from panel
application. Imported faces must not execute arbitrary code.

## 4. Performance and resource use

- [ ] Instrument sensor polling, render/encode, writes, reply waits, and total latency.
- [ ] Establish baseline CPU, memory, wakeups, and subprocess counts.
- [ ] Share metric snapshots; poll only needed sources at independent intervals.
- [ ] Stop hidden previews; schedule clocks at their visible change boundaries.
- [ ] Cache static layers and bound media/thumbnail caches and sensor history.
- [ ] Keep only the latest pending frame; never overlap protocol transfers.
- [ ] Measure required settle times separately from reply deadlines.
- [ ] Experiment with parsed replies, write batching, and firmware-supported deltas.
- [ ] Keep conservative fallbacks and prove improvements with hardware soak tests.

Baseline observed during adoption: synthetic sensor rendering/BGRA/mask took
about 9.5 ms combined on the development machine; each overlay uses 921,600
color bytes and at least 7.3 seconds of configured reply waits, plus the refresh
delay and transfer time. This is a starting observation, not a cross-device
benchmark or a promise that the waits can safely be removed.

Exit criterion: measured reductions in latency and resource use with no increase
in visual failures, reconnects, or stalled transfers.
