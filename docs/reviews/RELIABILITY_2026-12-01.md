# Reliability, latency and resource pass — December 2026

## Managed handoff

[PR #41](https://github.com/sameer-b/lumi/pull/41) implements a negotiated
installer handoff without TURNOFF, after verifying the control socket's PID against
systemd MainPID and the owner's advertised capability. Default stop/SIGTERM and
system shutdown still power off. Legacy/unsupported owners retain normal stop.
Shutdown completes accepted work, rejects new work, preserves the first explicit
choice, and survives a disconnected client. The installer remains standard-library
only before dependencies exist.

Three native managed handoffs completed ready with playback in **7.495, 9.866 and
9.810 seconds**, including finishing previous work. All retained settings, changed
to a new owner PID, and recorded no HELLO/EIO/dormant-wake/reconnect error or new
failure counts. This addresses the observed upgrade power-off/re-enumeration
race; it does not establish cold-boot or uninterrupted visual playback behavior.

Face replies now provide request-specific queue and execution durations and the
successful transfer profile. The GUI and benchmark surface these fields. Serial
waits and packet bytes are unchanged; compatibility fallbacks and queueing can
still exceed five seconds. Timing is diagnostic, not a hard latency guarantee.

Rc15 passed **522 source tests** plus the packaging skip and **523 final
wheel/source-archive tests**, including staged upgrade/rollback. Static checks
and protocol packet regressions passed; the local build is retained as rollback.

## Sensor freshness

[PR #42](https://github.com/sameer-b/lumi/pull/42) adds opt-in live sensor status
for the selected Face's bindings and fallbacks. It shows reading age, delayed
samples and unavailable/warming channels. Metadata follows provider precedence,
configured polling periods and existing expiration. It never preserves expired
samples or pretends a missing reading is zero. Older owners work without age fields.

One bounded asynchronous snapshot read runs at a time, at most every two seconds.
No service startup or serial operation is issued. Hidden/minimized views pause,
hidden replies are discarded, and close releases the worker/modal. Visible views
use the existing preview lease and temporarily increase polling; resource trials
keep this diagnostic view closed.

Rc16 passed **536 final installed-wheel/source-archive tests**. All **7,680** prior
render/wire-frame hashes match exactly. Static audit and inspected offscreen
captures pass. Tests cover long provider intervals, precedence, expiration,
legacy metadata, missing channels, bounded reads, hide/minimize/close and disposal.

## Controlled interval comparison

The experiment uses the same frozen active Face and video, one owner/version,
20-second warmup and four 120-second windows in **2 / 30 / 30 / 2 second** order.
It measures the existing refresh-delay option; this is not a before/after-version
benchmark. CPU is owner process CPU divided by elapsed time, expressed as a
percentage of one core; external command CPU is not included. Provider counts,
frame counts, fallback counts and RSS are recorded independently.

| Window | Refresh delay | Owner CPU (% one core) | Frames | Sensor subprocess launches | Conservative transfers |
| --- | --- | --- | --- | --- | --- |
| 1 | 2 s | 1.344% | 13 | 16 | 3 |
| 2 | 30 s | 0.333% | 4 | 8 | 0 |
| 3 | 30 s | 0.423% | 4 | 8 | 0 |
| 4 | 2 s | 0.619% | 6 | 16 | 1 |

Across equal 240-second observation totals per setting, owner CPU was **0.982% vs 0.378%** (observed reduction **61.5%**). Sent frames were **19 vs 8** (57.9% fewer), and sensor subprocess launches **32 vs 16** (50% fewer). No stage failures or owner/playing-state changes occurred.

RSS ranges overlapped: **52.96–57.22 MiB** at two seconds and **54.52–57.91 MiB** at thirty. No memory-reduction claim is made. Natural sensor values and firmware fallback rates varied; the two short-delay windows also differed substantially. The original Face was restored, temporary aliases removed, and no comparison errors were recorded.

These observations do not measure wall power or actual kernel wakeups. The host
continued ordinary development activity outside the owner. ABBA order reduces
simple warmup/drift effects but four short windows do not establish a universal
saving. Context switches are not relabeled as wakeups; RAPL is not used as an
application-specific or wall-power measurement.

## Lifecycle and hosted limits

Two explicit **panel** power-off/wake cycles observed the awake USB port
disappear, then restored ready state, media and the saved Face with the same
owner PID and unchanged settings. Neither initial wake request failed. Recorded
cycle times were 31.451 and 31.486 seconds **including an explicit eight-second
overlay settle observation** after ready/playback; the raw helper's
`ready_playing_s` field includes that settle and is not a pure wake latency.
Native sample ages and dialog hide/close also passed. The actual rc15→rc16
installer handoff completed without the earlier startup EIO/wake cycle. All 110
installed runtime resources match the final audited rc16 wheel. Rc15 is retained
as rollback. A core-only environment on Python 3.14 passed **482 tests with 54
optional skips**; minimum Python 3.9 syntax is checked statically, not a substitute
for executing the blocked hosted matrix.

GitHub reports repository Actions enabled and the workflow active, but dispatch
still fails with **HTTP 422: Actions has been disabled for this repository**.
Reasserting the existing enabled setting was already tried in issue #27; it is
not an application-code repair. Local evidence and exact-head authorized merges
remain separate from hosted CI. No new official release is published.

The PC is not rebooted or suspended during this run, and no physical unplug or
continuous visual observation is claimed. Those checks remain open in #10.
Kernel wakeup/idle-power and clean cross-distribution qualification also remain.
Private raw logs, artifacts, benchmark scripts and protection audits are retained
under `~/.local/state/lumi/validation/20261201-handoff` and
`~/.local/state/lumi/validation/20261201-freshness`.
