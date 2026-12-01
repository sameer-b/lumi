# Requested feature batch — completion evidence

## Delivered and merged

- [PR #36](https://github.com/sameer-b/lumi/pull/36): queued/applying feedback,
  elapsed time, errors/retry, Save / Save and apply / overwrite with conflict checks.
- [PR #37](https://github.com/sameer-b/lumi/pull/37): reply-aware ROM89 timing,
  per-frame conservative fallback and foreground queue priority.
- [PR #38](https://github.com/sameer-b/lumi/pull/38): independent text backgrounds,
  opacity, padding/radius, border color/thickness; persistent last-applied name/time;
  configurable refresh delay; hidden/minimized preview savings and static checks.
- [PR #39](https://github.com/sameer-b/lumi/pull/39): seven colorful/maximalist/minimalist
  Faces, gallery search/category filters, keyboard discovery and updated documentation.

Local rc14 is installed at the managed current pointer, with rc13 retained as
rollback. All 109 package runtime resources match the final audited wheel byte
for byte. Desktop diagnostics and dependency checks pass. Existing GUI windows
and drafts are retained; reopening Lumi loads the new gallery controls. Live
configuration changes after testing are left in place rather than restoring an
old library copy over them.

## Regression and static checks

- Rc13: 497 source tests plus one packaging-only skip; 498 artifact tests.
- Rc14: 510 source tests plus one packaging-only skip; **511 final wheel/source-archive
  tests**, executed outside the checkout, including real staged upgrade/rollback.
- **7,680 deterministic frame/mask cases**; all **4,320 legacy hashes** match exactly.
  The seven new Faces pass mask budgets for all twelve fonts, both units and both
  clock formats, and portable-sharing tests without packaged artwork/fonts.
- Python 3.9 AST parsing, pinned Ruff 0.17.6 correctness and Bandit 1.9.4 medium/high
  checks pass. This does not replace executing the disabled hosted Python matrix.
- Inspected per-layer dialog, filtered gallery and collection contact-sheet captures.

Confirmed review fixes include bounded error replies (oversized Unicode failures
previously exceeded the control envelope), explicit loop closure bindings, compiled
layout reuse, preview timers stopping while hidden/minimized, and active sensor
polling respecting longer explicit delays. Scheduling tests establish these
reductions; no universal RSS or idle-power improvement is claimed. Clock-only
Paper/Focus activate no native providers. Serial packet content and serialization
remain unchanged.

## Native latency and scope

The earlier rc12 dedicated run completed 18/18 requests below five seconds,
median 4.501 s and max 4.578 s. Rc13's three follow-ups took 4.42–4.52 s.

Rc14 applied all sixteen built-ins using temporary aliases: median **4.539 s**,
**14/16** end-to-end requests below five seconds, maximum **9.147 s**. All requests
returned ready with media playing and the temporary entries were removed. The
owner snapshot after this pass had twenty apply operations (including concurrent
foreground requests), all below **4.747 s**; slower complete benchmark requests
therefore included queue time. A later snapshot includes a subsequent **8.050 s**
operation and conservative fallback counters. Missing/unrecognized ACKs retain
full timing; queueing, startup and reconnects can also exceed five seconds.
There is no universal sub-five-second or independent visual-acknowledgment claim.

Native upgrades reproduced the known initial serial reenumeration/EIO, followed
by automatic wake/reconnect and playback restoration. Readiness checks waited for
both ready state and media playing, not just socket availability. Physical boot,
suspend/unplug/shutdown validation remains open (#10).

## Final read-only observation

A separate five-minute rc14 observation completed with **31 samples**, **zero
recorder errors**, one owner PID, ready/media-playing state at every sample, and
no new recorded stage failures. It observed **39 sent frames**, including **eight
conservative fallback transfers**. Owner CPU averaged **1.277% of one core** over
this mixed workload; RSS stayed **100.42–100.49 MiB** (final 100.48 MiB). This short
observation follows the separate earlier eight-hour baseline; it is not a new
eight-hour soak, controlled power comparison or continuous visual inspection.

## Audits and remaining work

Hosted workflow dispatch still returns HTTP 422 because Actions is disabled (#27).
PRs #38/#39 were merged at their exact tested heads under the maintainer's standing
authorization. Required checks remained configured; administrator enforcement was
restored immediately, with complete before/after protection equality verified.
No hosted statuses or later official releases were fabricated.

Private local evidence roots are `~/.local/state/lumi/validation/20261201-controls`
and `~/.local/state/lumi/validation/20261201-collections`, containing logs, hashes,
artifact provenance, native reports and protection audits. Remaining physical,
hosted-publication and firmware limits are in [MAINTAINER_ISSUES.md](../MAINTAINER_ISSUES.md).
