# Measure performance before changing the protocol

Lumi records bounded timings and counters in the service process. Collection
does not start a sampler thread, launch profiling tools, write measurement files,
or add device commands. It adds clock reads and arithmetic to existing work.
Detailed stages have at most 64 aggregate entries and counters at most 32;
there is no growing sample history. Measurements reset when the owner restarts
and remain available across reconnects and renderer replacements.

## Running service

```bash
lumi perf
lumi perf --json > before.json
# Use Lumi normally for a measured interval.
lumi perf --json > after.json
```

`perf` connects directly to an already running owner. It does not start, wake,
or reset a panel or change settings. Since 0.2.0rc2 reports use a thread-safe read-only handler and remain available
during uploads/transfers; they never enter the device queue. Earlier previews
queue reports and may exhaust short client timeouts during normal transfers. An older owner without this API
must be upgraded/restarted through the normal installation workflow.

The JSON schema version is 1. Durations are milliseconds and each stage has
count, failures, total, mean, min, max, and last duration. Counters are cumulative.
Compare counter/total-duration differences between snapshots with the same PID
to inspect a particular interval. Reports exclude their own queue/operation
duration, while process resource totals include all owner activity.

| Stage or counter | Meaning |
| --- | --- |
| `service.queue` | Accepted request waiting time before owner execution; excludes the performance request |
| `operation.*` | Execution time and failures for GUI/CLI operations |
| `service.tick` / `service.loop_iterations` | Scheduled owner work and loop iterations, including idle checks |
| `sensors.poll` | Overall renderer poll, including initial priming |
| `sensors.clock`, `.psutil`, `.lm_sensors`, `.nvidia`, `.other` | Per-provider polling; custom providers share one bucket |
| `sensors.subprocess_attempts` | Built-in lm-sensors/NVIDIA process launch attempts, including failed attempts |
| `media.fingerprint`, `media.upload_cache_hits`, `media.upload_cache_misses` | Upload identity hashing and connection-scoped reuse decisions |
| `layout.static_cache_hits`, `.static_cache_misses` | Static text/plate raster reuse; oversized rasters remain misses |
| `overlay.render`, `.diff`, `.budget` | Layout rendering, frame comparison, and Face mask-budget validation using the prepared mask |
| `overlay.bgra`, `.mask` | Color serialization and transfer mask encoding |
| `overlay.tick` | Complete renderer tick, including polling and any transfer |
| `overlay.transfer` | Device send method and reply handling; raw-image calls also encode, while renderer calls supply an already prepared frame |
| `usb.overlay.*_write` | Overlay bulk writing plus output flush |
| `usb.overlay.*_wait` | Four observed reply-drain windows; configured windows remain 2.0/2.0/0.3/3.0 seconds |
| `usb.read_poll`, `.read_sleep`, `.read_text` | Low-level reply polling, deliberate drain sleeps, and the whole drain call |
| `usb.overlay.wait_budget_ms` | Sum of requested overlay reply windows, not measured minimum safe settle times |
| `usb.helper_write_calls`, `usb.wire_bytes` | Completed `WriteData` calls/bytes from Lumi media helpers, including padding and command packets |
| `usb.read_polls`, `usb.reply_bytes` | Reply polls and received bytes; reply contents are not stored |
| `overlay.color_bytes`, `.mask_bytes`, `.mask_runs` | Completed overlay bulk payloads; mask terminator/padding excluded |
| `overlay.frames_sent`, `.send_failures`, `.unchanged_skips`, `.budget_skips` | Completed sends, send failures, unchanged frames, rejected live mask budgets |

Stages nest: `overlay.tick` includes frame encoding and `overlay.transfer`, which includes write
and reply stages. Do not add all stage totals together. A failed partial write
can have transmitted bytes that are not counted as completed helper writes.
The report does not cover every vendored driver's write or child-process CPU.
Frame completion means the method returned successfully, not that firmware
acknowledged the visible result.

Process fields include elapsed time, CPU seconds/average utilization, current
RSS, peak RSS for the current process image, and voluntary/involuntary context
switch deltas. CPU is for the owner and its threads, excluding children; an
average can exceed 100% when multiple threads run on different cores. The GUI
is a separate process. Context switches and loop iterations are not kernel
wakeup measurements. RSS/peak are Linux `/proc/self/status` estimates and are
`null` when unavailable; peak includes imports/startup before collection began.
See [Python resource accounting](https://docs.python.org/3/library/resource.html)
and [Linux process memory fields](https://docs.kernel.org/filesystems/proc.html).

## Offline Face benchmark

```bash
lumi benchmark --face builtin:telemetry --frames 120 --json > changing.json
lumi benchmark --face builtin:telemetry --frames 120 --static --json > static.json
```

The benchmark uses the production renderer, diff/skip/budget logic, and encoder,
with synthetic readings and an in-memory sink. It never opens a panel, polls
native sensors, launches a utility, starts a service, changes settings, or sends
USB commands. Frame count is bounded to 1–1000. Changing mode alternates normal
and extreme sample values; static mode holds readings steady. Periodic forced
refreshes at ticks 60/120 remain part of the production behavior.

Ticks run as fast as possible, with no refresh-interval or USB waits. These are
processing costs, not panel frame rates or idle-service CPU percentages. The
synthetic `sensors.poll` timing is sample creation, not hardware sensor latency.
CPU/elapsed measurement begins after definition validation and before renderer
construction; peak memory includes earlier imports/validation. JSON includes
Python/Pillow/NumPy/platform metadata. Compare the same Face, defaults, fonts,
frame count, dependency versions, machine load, and code revision. Record the
revision separately when comparing unreleased checkouts with the same version.

## Initial development baseline

One run at the introduction of this instrumentation, with `builtin:telemetry`,
120 ticks per mode, Linux 7.3.6-1-cachyos x86_64, 18 logical CPUs, Python 3.14.10,
Pillow 13.0.0, NumPy 2.5.5, and the development machine's installed fonts:

| Measurement | Changing | Static |
| --- | ---: | ---: |
| Measured elapsed / CPU seconds | 2.168 / 2.358 | 0.184 / 0.183 |
| RSS / peak RSS, MiB | 45.20 / 46.21 | 44.21 / 45.25 |
| Mean render, ms per tick | 1.459 | 1.170 |
| Mean mask-budget validation, ms per changed frame | 8.002 | 8.014 |
| Mean BGRA / mask encoding, ms per sent frame | 0.672 / 7.760 | 0.810 / 7.605 |
| Mean complete tick, ms | 18.065 | 1.528 |
| Frames sent to the memory sink / unchanged skips | 120 / 0 | 3 / 117 |

This is a single-machine observation with instrumentation enabled, not a
cross-device benchmark. That revision performed duplicate mask work in budget
validation and transfer encoding; the comparison below measures its removal. Static ticks
still render before comparing; caching and change-boundary scheduling need
separate evaluation. No physical USB or live-owner resource baseline was
collected here. Existing overlay reply budgets total 7.3 seconds per transfer;
shorter waits still require visual hardware testing and soak evidence.

## Reusing the prepared mask

The renderer now prepares an immutable `EncodedOverlay` containing a matching
BGRA/mask pair. Face budget validation reads that mask's record count, and the
device sends those same bytes. Direct `Device.push_overlay_frame` callers can
still supply a PIL image or path. Dimensions and payload lengths are validated
before commands are issued. Each encoded payload is released after its tick;
the renderer retains its existing RGBA comparison baseline, without adding a
persistent encoded-frame cache.

For renderer sends, encoding now happens before `overlay.transfer`; compare
`overlay.tick` for total processing/transfer cost across this change. The
`overlay.budget` stage now measures the prepared-mask length check rather than
a second mask encoding. Physical command order, packet bytes, reply windows,
unchanged-frame skips, periodic refreshes, and failure/reconnect policy remain
the same.

Compared the merged instrumentation baseline (`9b28ac6`) with this change using
three fresh Python processes per mode/revision, 120 Telemetry ticks each. Every
benchmark subprocess used `OPENBLAS_NUM_THREADS=1`, `OMP_NUM_THREADS=1`, and
`MKL_NUM_THREADS=1` to reduce short-run CPU noise from library thread activity.
Other environment/dependency versions match the initial baseline above. Values
below are medians of the three runs:

| Measurement | Changing before | Changing after | Static before | Static after |
| --- | ---: | ---: | ---: | ---: |
| Elapsed seconds | 2.152 | 1.162 | 0.185 | 0.178 |
| CPU seconds | 2.146 | 1.159 | 0.185 | 0.177 |
| Mean complete tick, ms | 17.925 | 9.683 | 1.542 | 1.480 |
| Mean budget validation, ms | 7.795 | <0.001 | 8.333 | <0.001 |
| RSS / peak RSS, MiB | 45.16 / 46.33 | 45.86 / 45.86 | 44.17 / 45.50 | 44.23 / 46.41 |
| Frames sent to memory sink | 120 | 120 | 3 | 3 |

Changing-mode processing used about 46% less CPU and elapsed time in this
comparison. Static mode had a smaller improvement because most ticks already
skip encoding/sending. Memory differences varied across modes and do not
establish a memory saving. These synthetic results do not imply a corresponding
physical refresh-rate gain; the panel's conservative reply windows still
dominate transfer time.

## Vectorized mask run detection

The per-pixel Python loop is replaced by NumPy visibility-boundary detection,
with vectorized record packing and capped-run splitting. Alpha remains visible
only above 15, runs cross scan lines, and output uses the same 24-bit start and
16-bit length fields. For compatibility, the reference encoder's one-pixel gap
after a capped run is preserved. Changing that behavior requires separate review.

Dimensions must be nonnegative integers covering at most 2²⁴ pixels, the run cap
must be an integer in 1–65535, and buffers must cover the requested pixels.
Trailing bytes remain ignored. A zero-sized mask is empty; a single visible
pixel now produces its five-byte record instead of overrunning the previous
four-byte output allocation. Existing supported-panel packet output, empty-mask
fallback, warning threshold, command sequence, and reply windows are preserved.

Compared the merged prepared-frame implementation (`9fba691`) against this
change using the same three-process, 120-tick, single-thread benchmark settings
described above. Median results for changing Telemetry readings:

| Measurement | Before | After |
| --- | ---: | ---: |
| Mask encoding, mean ms per sent frame | 7.558 | 0.113 |
| Complete tick, mean ms | 9.998 | 2.642 |
| Measured elapsed seconds | 1.200 | 0.317 |
| Measured CPU seconds | 1.197 | 0.316 |
| Frames sent to memory sink | 120 | 120 |

Changing-mode CPU and elapsed time fell about 74% in this comparison. Static-mode
CPU was approximately unchanged (0.176 vs 0.180 seconds), with three sends and
117 unchanged skips in both revisions; rendering/noise dominates that workload.
These are synthetic processing results, not physical-panel refresh rates.

A separate `tracemalloc` comparison of three warmed encoder calls on one
prepared Telemetry BGRA input recorded median peak traced allocations of
922,857 bytes before and 466,764 bytes after. Input creation, imports, and
rendering were outside tracing, and output bytes were identical. This measures
tracked allocation in the tested build, not all native allocations or process
RSS. The new encoder replaces the fixed four-bytes-per-pixel output scratch
buffer with two visibility/transition buffers and arrays proportional to run
count. Highly fragmented/capped inputs need more temporary arrays than compact
Faces; this result does not establish a general process-memory reduction.

## Static raster reuse

Compared warmed cached/uncached rendering of one 480×480 layout containing a
full background plate, twenty static labels, and one dynamic temperature label.
Three alternating runs per mode rendered 120 frames each using the same font
context and single-thread environment settings. Median CPU/elapsed seconds were
0.843/0.845 uncached and 0.150/0.151 cached. Cached tiles occupied 232,760 bytes.
Output bytes were identical in both modes. This measures a static-label-heavy
composition workload, not all Faces or physical transfer speed. The full-screen
plate exceeded the tile budget and remained uncached.

## Finite physical evidence recording

`lumi soak --output NEW.jsonl` records read-only owner samples for eight hours
(default spacing: 60 seconds). It stops on the first failed/timed-out report,
never starts the service, and never replaces an existing file. Durations are
limited to 24 hours; output is private and limited to 64 MiB. This command helps
collect evidence; running it does not by itself validate visible output or
kernel wakeups. See [the hardware handoff](HARDWARE_VALIDATION.md) for exact
limits, comparison rules, lifecycle checks and remaining protocol experiments.
