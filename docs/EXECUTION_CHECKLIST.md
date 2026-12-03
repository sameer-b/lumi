# Maintenance execution checklist — December 2026

This tracks the user's current AFK instructions. Changes receive audit PRs,
regression-tested artifacts, staged installation/rollback, and automatic merge.
Hosted Actions being disabled is an external blocker (#27), so local evidence is
recorded separately; authorized merge exceptions restore branch protection.

## Requested work

- [x] Prioritize measured sub-five-second Face application on this ROM89 panel, with conservative fallback: final 18/18 run, median 4.50 s, max 4.58 s (PR #37).

- [x] Ship Save / Save and apply / overwrite for user Faces, with conflict checks (#36).
- [x] Ship visible queued/applying/error/retry feedback with elapsed time (#36).
- [x] Persist and display what/when was last successfully applied.
- [x] Per-text-layer background color/opacity, padding/corner radius in pixels, border color/thickness, with explicit overrides of global styling.
- [x] Make per-Face refresh delay configurable without changing conservative USB waits.
- [x] Run static analysis, review findings, fix confirmed bugs and add repeatable checks.
- [x] Find and measure further performance improvements; retain exact output comparisons.
- [x] Add more colorful, maximalist and minimalist themes with offline previews/sharing.
- [x] Re-run regression testing against final built artifacts, not only source checkouts.
- [x] Install verified builds while preserving current settings and rollback.
- [x] Merge all completed audit PRs and verify protection restoration.

## Missing features selected for implementation

- [x] Gallery search/category filtering for the growing theme collection.
- [x] Explicit last-applied time after reopening the GUI, including other clients.
- [x] User-controlled refresh delay in gallery, editor, CLI and shared Face defaults.
- [x] Keyboard-friendly apply/retry status and durable editing controls.
- [x] Built-in colorful/maximalist/minimalist collections with searchable names and role-derived category filters.

## Deferred items requiring separate evidence or product scope

These are documented limitations, not completion claims or requests for approval.

- Cold power-on and remaining native/physical qualification (#10); attended suspend
  and warm reboot are completed below, with the resume timeout/delay retained.
- Isolated idle/wall-power measurements and fresh/cross-distribution desktop installs;
  actual kernel baseline and controlled interval measurements are completed below.
- Firmware-dependent USB settle-time experiments/delta updates; retain conservative transport.
- Real-time blur/refraction of playing video is unavailable through this panel's compositor.
- Hosted release publication and full CI matrix while GitHub Actions remains disabled (#27).
- Hardware RGB-controller integration/color-cycling animation is outside static Face themes.

The initial feature batch delivered rc13 controls (#38) and rc14 collections/search
(#39); later reliability, organization and native rc19 work is recorded below.
Final artifact/install/merge evidence is recorded in the audit PRs. Remaining native
and external issues are summarized in [MAINTAINER_ISSUES.md](MAINTAINER_ISSUES.md).

## Follow-up reliability pass

- [x] Investigate common startup EIO and ship negotiated display-preserving handoffs (#41).
- [x] Report request-specific Face queue/execution time and compatibility profile (#41).
- [x] Run paired 2/30/30/2-second native CPU/RSS/provider/frame comparisons.
- [x] Ship live sensor age/delayed/missing diagnostics with bounded visible-only reads (#42).
- [x] Exercise two explicit panel power-off/wake cycles and preserve settings/media.
- [x] Recheck repository Actions settings and dispatch; external HTTP 422 remains (#27).
- [ ] Complete cold power-on and remaining physical/native-credential qualification (#10); retain the measured attended suspend limitation.
- [ ] Restore hosted execution before publishing another official preview.

See [reliability evidence](reviews/RELIABILITY_2026-12-01.md) for exact methods,
counts, timing scope and limitations. The remaining two items are not software
completion claims.

## Cleanup and organization pass

- [x] Ship explicit protected cleanup; retain current/rollback/live processes and an extra inactive build (#44).
- [x] Reclaim obsolete native environments and verify a live older interpreter is preserved.
- [x] Add bounded ACK arrival/byte/fallback diagnostics without changing USB timing (#44).
- [x] Capture real missing-reply cases; retain conservative behavior while bus attribution remains open.
- [x] Ship local favorites/tags with combined filters and isolated errors (#45).
- [x] Ship scoped editor nudging/reordering and atomic multi-layer undo (#45).
- [x] Test final artifacts/core profile, install rc18 and auto-merge audit PRs.

See [organization evidence](reviews/ORGANIZATION_2026-12-01.md). Hosted CI,
physical qualification and firmware-versus-USB ACK attribution remain open.

## rc18 release-readiness evidence

- [x] Capture only the identified LCD with a verified matching usbmon module; restore module state afterward.
- [x] Analyze a complete loss-free HCD trace, all outgoing byte counts and observed ACK/endpoint errors.
- [x] Add reproducible filtered-capture, analysis and restart-safe report tooling with tests.
- [x] Start an independent eight-hour rc18 read-only soak and schedule its automatic local report.
- [x] Verify the completed rc18 eight-hour report after its scheduled finish: 481 samples, one owner, no recorded application-stage failures; 626 timing fallbacks remain visible.
- [ ] Finish remaining cold/native physical qualification and restore hosted execution; attended suspend and warm reboot are recorded below.

The completed soak result is recorded in [package/soak evidence](reviews/ARCH_PACKAGE_2026-12-01.md); the earlier [trace document](reviews/USB_TRACE_RC18_2026-12-01.md) records its running state at that time.

## Arch official repository preparation

- [x] Research the official admission route without AUR publication; document the maintainer decision and possible driver exception.
- [x] Inspect current installer/dependencies and identify distribution packaging and migration gaps.
- [x] Build and validate a pinned rc18 candidate in a clean official Arch environment; test pacman lifecycle and matching rebuilds.
- [x] Validate native migration, unchanged settings, user-confirmed output and a fresh connection under packaged device permissions.
- [x] Repeat the candidate build with standard Arch devtools and official core/extra chroots.
- [x] Audit pinned font binaries/full licenses and independently regenerate all procedural artwork.
- [ ] Verify fresh-credential native early boot and remaining identities.
- [ ] Obtain an interested Arch maintainer and complete official inclusion review.

See [Arch distribution plan](ARCH_DISTRIBUTION.md) for the dependency mapping,
filesystem contract, USB permission review, migration checks and unsent proposal.
No AUR upload or official inclusion is claimed.

See [package evidence](reviews/ARCH_PACKAGE_2026-12-01.md) for the candidate,
559-test result, explained lint warnings and remaining qualification limits.

Deliberate unplug/replug recovery testing is deferred by maintainer direction and
is not a release gate. It remains untested; see the current scope in
[hardware validation](HARDWARE_VALIDATION.md#current-scope).

## Attended lifecycle pass

- [x] Observe actual suspend/resume, unchanged settings, automatic recovery and user-confirmed correct video/overlays.
- [x] Retain the resume write timeout/reset and roughly 22-second first-overlay recovery as a limitation.
- [x] Prepare a persistent, read-only one-shot checker for the authorized reboot.
- [x] Inspect the changed boot identity, automatic startup, matching Face/playback, unchanged settings and user-confirmed visible output; cold power-on remains distinct.

See [lifecycle evidence](reviews/LIFECYCLE_2026-12-01.md). Warm reboot is verified;
cold power-on and the suspend recovery delay remain separate.

## Kernel and package permission evidence

- [x] Measure actual kernel scheduler wakeups for the captured owner tasks and CPU idle exits through private perf counters.
- [x] Read CPU-package energy counters with explicit host-workload/profiler scope; do not claim wall power or controlled idle.
- [x] Verify candidate 0660/uaccess permissions for the awake panel's serial and raw USB nodes, then restore original rules and ACLs.
- [x] Complete full native package migration with preserved settings and user-confirmed output.
- [x] Complete a controlled refresh-delay kernel-wakeup comparison with the same frozen Face/media and restore exact settings.
- [ ] Perform isolated idle/wall-power comparisons and remaining headless/asleep permission tests.

See [measurement and permission evidence](reviews/KERNEL_ACTIVITY_2026-12-02.md).

## Native package follow-up

- [x] Install the validated package without upgrading/removing existing dependencies; preserve rollback environments and managed overrides.
- [x] Verify native paths, service enablement, package integrity, fonts and successful display restoration.
- [x] Retire the legacy 0666 rule; validate active-session access and fresh-process uucp access without a named-user ACL.
- [x] Add package-aware CLI rollback protection, ownership-failure refusal and matching repair guidance; test package and retained-private behavior.

See [native migration evidence](reviews/ARCH_NATIVE_2026-12-02.md). Official Arch
acceptance is not implied by a successful local installation.

Rc19 [guard qualification](reviews/PACKAGE_GUARD_2026-12-02.md) includes archive,
core/private, package-owned command and real native package rollback evidence.

Standard [devtools and provenance evidence](reviews/ARCH_DEVTOOLS_2026-12-02.md)
records 581 passing tests, identical installed payload and complete asset notices.

The [kernel interval trial](reviews/KERNEL_INTERVAL_2026-12-02.md) adds actual
perf wakeup counts; it does not claim wall power or a software-version comparison.

## Local interpreter matrix follow-up

- [x] Run actual Python 3.9 core and Python 3.11 desktop suites outside the checkout against the audited rc19 wheel/source archive.
- [x] Verify absent core optional dependencies, present desktop dependencies and installed-module origins.
- [x] Rebuild on both interpreters and compare all runtime files; run pinned 3.11 static and release-content checks.
- [ ] Restore hosted execution and rerun its configured Ubuntu profiles before publication.

See [local matrix evidence](reviews/PYTHON_MATRIX_2026-12-02.md), including the
corrected standalone-script harness command and retained initial failure logs.

The [December 2 readiness audit](reviews/READINESS_2026-12-02.md) maps the named
requirements to source/test/runtime evidence and lists the concrete external or
physical action needed for every remaining gate. The full roadmap is incomplete.

## Personalized fresh-install defaults and private restore

- [x] Capture the active Face and brightness as first-install defaults without
  overwriting existing users' saved settings.
- [x] Keep private media/settings out of public source and package; add
  checksummed backup and safe restore utilities.
- [x] Restore all 72 archived files into an isolated fresh home and verify
  payload hashes plus relocated video path.
- [x] Run Python 3.9 core and Python 3.11 desktop profiles on rebuilt rc20
  wheel/sdist; verify byte-identical runtime payloads and static audit.
- [x] Build and inspect the standard Arch rc20 candidate and confirm the
  package contains no private media or backup.
- [x] Merge the audited change and install it while preserving current settings.

See [default setup and restore evidence](reviews/DEFAULT_SETUP_2026-12-02.md).
