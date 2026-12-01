# Autonomous adoption status

The maintainer authorized executing the established roadmap, creating audit PRs
and merging them automatically after required checks. Master is protected,
including administrators, by Python 3.9 core and Python 3.11/3.14 desktop checks.
No human approval is required; all implementation PRs used that path.

## Implemented and merged

| Audit PRs | Result |
| --- | --- |
| #1–#9 | Maintained baseline, diagnostics/CI, persistent owner/API, staged install/rollback, atomic settings, local Faces, Setup, performance instrumentation and mask optimizations |
| #11–#14 | Governance/status, sharing controls, bounded previews, durable accepted upload inputs, conversion cache/leases and connection-scoped upload reuse |
| #15–#16 | Shared asynchronous sensor snapshots, independent provider scheduling, clock boundaries, bounded static raster/image caches |
| #17–#18 | Attributed portable image/font bundles, bounded native inspection, resource recovery, declarative groups/palettes/variables |
| #19–#20 | Visual editor with snapping and bounded undo, validated save-copy/application, opt-in verified community gallery and contribution workflow |
| #21–#22 | Qualified preview automation, artifact audits/provenance, bounded noisy reply drains, finite read-only soak capture and hardware handoff |

The complete desktop suite has **371 passing tests** plus a separately executed
real installed-environment smoke test. CI installs built wheels and tests shipped
in source archives outside the checkout, checks desktop dependencies, and runs
real isolated staged upgrades/rollback. Every implementation PR passed required
CI before merge. Offscreen editor/catalog captures were inspected; these are
not native desktop or physical-panel evidence.

## Numbered preview

Release candidate **0.2.0rc1** is tagged at
`9fae8b7a39dd8410275b9a8d4284852c954960d6`. Master CI passed before tagging.
The [release workflow](https://github.com/sameer-b/lumi/actions/runs/46468884069)
reruns exact-tag checks, audits distributions and publishes a qualified
prerelease with wheel/source artifacts, checksums, provenance and limitations.
[The preview is published](https://github.com/sameer-b/lumi/releases/tag/v0.2.0rc1).
A fresh download passed checksum verification, matching-artifact audits,
`pip check`, desktop diagnostics and **371 source-archive tests against the
installed wheel**, including real isolated staged upgrades/rollback. The wheel
was imported from its fresh environment's site-packages, outside the checkout.
See [release evidence](releases/0.2.0rc1-evidence.md). The numbered-preview
publication checkbox is complete; stable/native/physical validation is not.

## Remaining roadmap work and maintainer handoff

The unchecked roadmap items require native desktop or physical observations:

- Clean supported native-desktop installation, menus/taskbar and source-free use.
- Media continuity, cold boot, suspend/resume, unplug/replug, recovery and shutdown.
- Physical-session CPU/RSS/kernel wakeups/subprocess baseline and overnight soak.
- Required settle times versus reply deadlines, parsed replies/write batching,
  firmware-supported overlay deltas, and physical soak proof for any changes.

These are tracked in [issue #10](https://github.com/sameer-b/lumi/issues/10).
The concrete procedure and read-only `lumi soak` recorder are documented in
[HARDWARE_VALIDATION.md](HARDWARE_VALIDATION.md). Context switches are not
kernel-wakeup measurements; successful ACKs are not visual validation. The
vendored direct-bitmap partial-update opcode does not establish overlay-delta
support while video plays.

Workaround: retain conservative full-frame protocol behavior and publish only a
qualified preview until evidence is supplied. Do not close these checkboxes from
mocks, logs or synthetic benchmarks. The roadmap remains incomplete while these
checks are open. No stable hardware/native-desktop validation claim is made.
The initial unattended publication run left the live host unchanged. The
maintainer subsequently authorized live installation/validation: 0.2.0rc1 and
then the corrected 0.2.0rc2 were staged and activated on CachyOS Wayland. Native
GUI/desktop-entry launch, editor move/undo and persistent-owner attach/detach
passed. The user confirmed visible MHz/GHz/Focus Clock changes with continued
video playback. A startup USB error recovered automatically; this is not an
uninterrupted-upgrade claim. See [native evidence](releases/NATIVE_VALIDATION.md).

PR #24 fixed monitoring requests queuing behind normal USB transfers. The
published 0.2.0rc2 uses thread-safe read-only snapshots; its downloaded artifacts
passed checksums, dependency checks and all 372 source-archive tests including
real staged installs/rollback. Version 0.2.0rc1 remains the live rollback target.
The maintainer explicitly authorized original-version removal; the unused legacy
environment was removed after launcher/process checks, preserving current and
rollback environments, settings and media. Live monitoring during a pending
transfer returned ten snapshots within 3.10 ms each. An eight-hour background
recording started at 17:31 UTC on 2026-11-30; completion/results remain pending.
No reboot, suspend or unplug test has been performed.

## Resuming work

Read this file, docs/ROADMAP.md, issue #10 and the latest audit PRs; inspect the
checkout before editing. Progress is durable in merged commits, audit PRs and
release evidence. No tool in this session can guarantee resuming this coding
thread automatically when account usage resets. Do not create an unrelated
application schedule and represent it as a coding-thread restart timer.

Background styling is being added in 0.2.0rc3 without changing the installed
0.2.0rc2 during its physical soak. A separate read-only postcheck is scheduled
for 5:33 p.m. Pacific, after the recorder's expected 5:31 completion, and writes
private JSON/Markdown results. These jobs do not require an agent/chat session
to stay open and do not visually inspect or disrupt the panel.
