# Roadmap readiness audit — December 2, 2026

The requested software batch is implemented and locally qualified. **The entire
adoption roadmap is not complete:** release, physical and official-distribution
gates below remain open. This audit reconciles the current requirements and
evidence, without treating those gates as completed or inventing new features
to substitute for them.

## Current authoritative state

At audit, master is `761a6b18b3006287567355f89a43fb41f92d5d8e` (PR #57).
Runtime source, tests, tools, installer scripts and project metadata have **no
difference** from the qualified immutable application source
`e8d047c46829c053281e7e4d2f61b5b06e576f96`; later commits add evidence/docs.
The running application is native pacman `lumi 0.2.0rc19-1`, system module and
`/usr/lib/systemd/user/lumi.service`, PID 112589, ready with the original Face
and media playing. Pacman reports 283 files with zero alterations. Its read-only
owner snapshot has no stage failures. No measurement/build job is being awaited.
The latest completed matrix and kernel experiment are terminal, successful jobs.

No PR was pending at audit. PR #57 is merged. Master retains all three required
Python profiles and administrator enforcement. Hosted execution was rechecked:
repository permissions say enabled/all actions, but actual workflow dispatch
still returns HTTP 422, “Actions has been disabled for this repository.”
Published releases remain rc1 and rc2; the installed rc19 candidate has not been
published as a newly qualified official release or accepted by Arch.

## Requirement-to-evidence audit

| Requirement | Evidence inspected | Verdict and scope |
| --- | --- | --- |
| Maintained fork, architecture and contributions | `CONTRIBUTING.md`, issue templates, single-owner service/API/session, storage/installer tests; [adoption status](../ADOPTION_STATUS.md) | Implemented: queue serialization, Qt-independent operations, atomic settings, staged private installs and community workflow |
| Dependable clean first installation | [Arch package lifecycle](ARCH_PACKAGE_2026-12-01.md), [native migration](ARCH_NATIVE_2026-12-02.md), source-archive installer tests | Partial: clean package/offscreen and real migration pass; fresh supported desktop first-run/menu/device qualification remains open |
| Clickable Face gallery, preview, import/export and ideas | Face/gallery/sharing/editor tests in the final artifact suites; opt-in pinned community catalog and contribution template | Software implemented, bounded data-only definitions/assets, offline collections and editable user Faces; physical transfer remains distinct from immediate preview |
| Fastest-core MHz/GHz and one-decimal GHz; AM/PM | `sensors.py` finite per-core maximum, Face GHz formatting, sensor/time-format tests | Implemented and regression-tested; historical visual confirmations cover telemetry/clock output |
| Fonts and styling | Font picker/editor, 12 pinned fonts; per-layer plates/overrides, background/border/padding/radius tests; [controls](CONTROLS_2026-12-01.md) | Implemented; panel binary visibility mask limits alpha appearance, and no real video blur/refraction is claimed |
| Three Apple-inspired Glass Faces, RGB and colorful/minimalist/maximalist collections | 16 installed built-in manifests, theme tests; [asset provenance](ARCH_DEVTOOLS_2026-12-02.md) | Delivered as original procedural artwork; no Apple artwork or RGB-controller integration |
| Save, overwrite, Save and apply in place | `EditorModel.save`, expected-document conflict protection, editor tests, PR #36 | Implemented for user Faces, with explicit copies for built-ins and conflict-safe overwrite |
| Application progress and last-applied name/time | GUI queued/applying/retry states, service success records, application-controls/service tests | Implemented; error states do not silently become successful application records |
| Configurable refresh delay and lower resource use | Gallery/editor/CLI/default options; [renderer review](2026-12-01.md), [native kernel trial](KERNEL_INTERVAL_2026-12-02.md) | Implemented and measured, with exact pixel/mask comparisons; interval tradeoff is user-controlled |
| Aim for sub-five-second application without regressions | [Latency trials](APPLY_LATENCY_2026-12-01.md), [batch scope](COMPLETION_2026-12-01.md), real ACK traces | Conditional target demonstrated (18/18 dedicated requests); missing replies, queues and recovery can exceed five seconds; guards retained |
| Stability, static analysis and final-artifact regressions | [rc19 guard](PACKAGE_GUARD_2026-12-02.md), [actual 3.9/3.11 matrix](PYTHON_MATRIX_2026-12-02.md), standard devtools 3.14 checks | Local qualification passes, including static analysis, rebuilt runtime equality, package/private rollback and byte-level render checks; not proof of zero possible bugs |
| Long-running and physical reliability | Completed 481-sample rc18 soak, [suspend/warm reboot](LIFECYCLE_2026-12-01.md), user-confirmed native output | Partial: one-owner zero-error application soak and attended recovery pass; suspend timeout/reset and about 22-second overlay recovery remain visible; cold power-on remains unverified |
| Install fork, preserve data and remove conflicting original installation | [Native package](ARCH_NATIVE_2026-12-02.md), [package guard](PACKAGE_GUARD_2026-12-02.md), active package paths/integrity | Native package runs without a shadowing private launcher/service; retained fork environments are deliberate rollback copies |
| Create audit PRs and automatically merge passing work | Merged PR #57, no pending PR, required-check/admin-enforcement state; recorded merge receipts | Executed under standing authorization with exact tested heads and verified protection restoration; no fabricated hosted checks |
| Official Arch repository distribution, avoiding AUR | [Arch plan](../ARCH_DISTRIBUTION.md), candidate recipe, devtools/artifact/license/migration evidence | Preparation complete; official inclusion is not achieved. No AUR upload or external maintainer message has been sent |

## Open gates and concrete next actions

| Gate | What is already established | What completion still needs |
| --- | --- | --- |
| Hosted CI and next qualified release | Actual local 3.9/3.11 profiles plus 3.14 Arch/private checks; repository Actions permissions enabled; fresh dispatch rejected | Account/repository execution restored externally, configured hosted checks on the exact release commit, then the existing tag/artifact workflow and download verification. Repeating the same permission toggles is not a remedy |
| Clean supported desktop install | Clean official-Arch package build/lifecycle, isolated dependencies/settings, staged private-installer smoke and native migration | A fresh supported desktop/device session with first-run setup, menus and actual video/overlays. Headless chroot or an existing settings-preserving migration does not prove this scope |
| Cold power-on and native fresh-credential early boot | Warm reboot and attended suspend are confirmed; active-seat and fresh-process uucp access pass | Normal attended cold startup/native manager credential refresh and physical observation. The prior per-user warm reboot does not qualify the later native package. No unattended disruptive tests are scheduled |
| Remaining device identities and resume behavior | Known awake ROM89 device works under narrowed package rules; timeout recovery is measured | Supported asleep/reset/other-device observations and packager USB-policy review. Deliberate unplug/replug remains deferred by user direction and is not a release gate |
| Idle/wall-power qualification | Actual owner-task kernel counts and scoped package-energy readings; controlled interval comparison | Controlled idle host and physical wall-power measurement equipment; no RAPL-to-wall-power substitution |
| Firmware-dependent batching/deltas | Full-frame transport and conservative fallback work; drop-free capture corroborates a missing ACK | Firmware capability/visible-output evidence before any experiment or new promise. Unsupported protocol work is not forced onto the running panel |
| Official Arch acceptance | Unmodified standard devtools build, full notices/provenance, lifecycle/migration and package guard | Qualified published source selection, an interested Arch maintainer, admission/name/policy review and Arch staff uploads. The unsent proposal is prepared; it is not acceptance |

The unfinished items require physical observations, equipment, external execution
restoration or Arch staff participation. No additional product change is identified
as necessary to satisfy the named software batch in this audit. Future organization
sharing ideas remain optional backlog, not an unlimited expansion of this run.
See [maintainer issues](../MAINTAINER_ISSUES.md) for the working handoff list.
