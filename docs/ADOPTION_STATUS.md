# Autonomous adoption status

The maintainer authorized continuing the established roadmap, creating audit
PRs and merging them after checks pass without waiting for human review.
Required checks protect master, including administrators. Human approval is not
required. Feature branches run CI through their PR; master also runs CI after
each merge. Repository auto-merge is enabled.

## Completed baseline

PRs #1–#9 established diagnostics, a persistent owner/API, staged upgrades and
rollback, atomic settings, the local Faces gallery, desktop Setup, performance
reports, and measured encoding optimizations. The existing suite has 253 passing
desktop tests plus the separately run installed-environment smoke check.

## Execution order

1. Complete local sharing controls and bounded caches.
2. Share sensor snapshots, schedule providers independently, and schedule clocks
   at visible boundaries while preserving serial exclusivity.
3. Add portable assets with bounded decoding, path validation, and round-trip tests.
4. Add the visual editor: snapping, groups, palettes, and declarative variables.
5. Add a curated community catalog using repository contributions and verified imports.
6. Exercise clean-install/release automation, build numbered preview artifacts,
   and finish every independently verifiable release check.
7. Keep physical-only checks open until actual evidence is available.

PR #12 completed local duplicate/reset/default controls and an 8 MiB
content-keyed preview cache. PR #13 pins accepted upload inputs across client
disconnects and source replacement. Current work adds bounded content/recipe
conversion caching with consumer leases and connection-scoped upload reuse.
PR #14 completed bounded conversion caching and connection-scoped upload reuse.
PR #15 shares owner/preview snapshots through one background native sampler
and schedules clock/date layouts at visible boundaries. PR #16 caches bounded static tiles and legacy images. Portable image/font
bundles are implemented next, including isolated decoding and recovery behavior.
Next: the visual editor and curated catalog, followed by release automation and
qualified artifacts.

The roadmap remains the acceptance checklist. Do not check an item off merely
because a related foundation exists. Each implementation PR records its tests,
observed results, and limits. Update this document as work is merged.

## Maintainer issue list

Physical/native-desktop validation is tracked in [issue #10](https://github.com/sameer-b/lumi/issues/10),
**Physical and native-desktop validation needed before stable release**. This
includes visual output/continuity, clean native-desktop use, disruptive lifecycle
tests, overnight physical soak, kernel-wakeup measurements, and safe minimum
settle times. Simulated behavior and USB replies cannot complete those checks.

Use conservative protocol defaults while these checks remain open. A numbered
preview can carry explicit limitations; a stable hardware-validation claim
requires the evidence in the release checklist. Do not suspend/reboot this host
or claim visual success while the maintainer is away.

## Resuming work

Read this file, docs/ROADMAP.md, open issues, and the latest merged audit PRs;
inspect the checkout before editing. The active conversation goal tracks the
remaining roadmap. No tool in this session can guarantee resuming this coding
thread when account usage resets. Durable commits, PRs, and this record are the
recovery path if execution is interrupted by usage limits.

PR #17 completed portable static image/font bundles: attributed/checksummed
manifests, isolated bounded decoding, staged budget validation, round-trip sharing,
and missing-asset recovery. All three required CI profiles passed before merge.
The visual editor now builds on a schema-3 declarative design model for reusable
groups, palettes, and variables; script execution remains unsupported.

PR #18 completed the validated schema-3 design model and passed required CI.
The next implementation adds the visual editor, preserving originals and using
the shared owner queue for explicit application.

PR #19 completed the visual editor and all three required CI profiles passed.
Current work adds the opt-in curated community gallery and contribution checks;
release automation and qualified preview artifacts follow.

Release preparation targets **0.2.0rc1**, a qualified community adoption preview.
The tag workflow reruns exact-commit checks and attaches audited distributions,
checksums, provenance and explicit limitations. Stable hardware/native-desktop
claims remain blocked on issue #10; release publication alone does not close it.

PR #20 completed the curated catalog and passed required CI. The remaining
physical protocol/performance checks now have a concrete handoff in
docs/HARDWARE_VALIDATION.md and finite read-only `lumi soak` evidence recording.
A newly found unbounded noisy reply drain is fixed without lowering normal
protocol waits. These tools do not check off physical evidence requirements.
