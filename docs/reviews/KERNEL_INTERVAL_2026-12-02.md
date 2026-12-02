# Native kernel refresh-delay comparison — December 2, 2026

The 30-second refresh-delay option reduced captured owner-task wakeups by
**72.7%** compared with two seconds in this short ABBA trial. Both
30-second windows agree closely. This compares an existing setting on one
version; it is not a before/after software-version benchmark or a wall-power claim.

## Method and integrity

Native pacman `lumi 0.2.0rc19-1`, CachyOS kernel `7.3.6-3-cachyos`,
GNOME/Wayland, the same ROM89 480×480 panel, playing video, frozen active
`user:rgb-pulse-edit` definition/options and owner PID 112589 throughout.
No GUI interaction, heavy build or test jobs were started during the windows.
Normal desktop/host activity and the observer remained present; this was not
an isolated idle host.

The interval sequence was **2 / 30 / 30 / 2 seconds**, with a 20-second warmup
and a separate 120-second kernel capture after each setting. Only interval
options changed; no Face files, styles, media or transport guards changed.
Settings/backup/application-record bytes were saved first. The original active
snapshot was reapplied after measurement and the original settings/backup/
application-record files restored. Full configuration-tree hashes match the
initial snapshot, excluding locks. The owner remains ready with the original
Face and video, the same PID and no new stage failures.

`tools/measure_kernel_activity.py` used private perf tracepoint counters across
18 online CPUs. Each capture retained the same three start/end owner tasks,
owner identity and online CPU set, with **1.0 running fraction** for every
counter and no new surviving tasks. Wakeup filters target those three tasks;
transient/new threads and sensor subprocesses are excluded. No global tracing,
USB rules, firmware timing or kernel settings were changed.

Read-only performance snapshots bracket each capture. Their elapsed intervals
include small API/observer overhead beyond the kernel's 120 seconds; owner CPU,
frame/provider counts and perf event counts therefore have slightly different
sampling boundaries. CPU percentages use the actual owner-snapshot elapsed time
and one core as denominator. Provider counts are subprocess attempts, not their
external CPU usage. The [machine-readable receipt](KERNEL_INTERVAL_2026-12-02.json)
retains exact durations and per-window values.

## Owner results

| Window | Delay | Owner CPU | Target-task wakeups | Sent frames | Provider attempts | Conservative transfers |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 2 s | 1.418% | 62,870 (523.9/s) | 16 | 16 | 0 |
| 2 | 30 s | 0.456% | 16,801 (140.0/s) | 4 | 8 | 0 |
| 3 | 30 s | 0.426% | 16,732 (139.4/s) | 4 | 8 | 0 |
| 4 | 2 s | 1.497% | 59,775 (498.1/s) | 15 | 16 | 5 |

Across approximately 240 kernel seconds per setting, two seconds produced
**122,645 wakeups (511.0/s)** versus
**33,533 (139.7/s)** at thirty seconds. Owner CPU was
**1.457% versus 0.441%**.
Sent frames were **31 versus 8**; provider attempts were
**32 versus 16**.
Every window recorded zero stage-failure deltas. Natural sensor values and
reply/fallback behavior can change results; four short windows do not establish
universal savings or continuous visual qualification. RSS endpoints are retained
in the receipt; no memory-reduction claim is made.

## Host counters and remaining limits

| Window | Whole-system CPU idle exits | CPU-package mean | Aggregate host CPU busy |
| --- | --- | --- | --- |
| 1 | 1,974,736 | 18.59 W | 3.41% |
| 2 | 1,469,084 | 14.96 W | 2.56% |
| 3 | 1,393,378 | 14.51 W | 2.47% |
| 4 | 1,544,814 | 14.69 W | 2.46% |

These CPU idle exits and RAPL package readings include other workloads and
profiling overhead. Aggregate CPU busy excludes idle and iowait from the first
eight `/proc/stat` counters; it is context, not workload isolation. Package energy
is not Lumi-specific energy or wall power. There were no RAPL wraps in these
captures. A controlled idle trial and physical wall-power meter measurements
remain open, as does comparison across software versions if a future optimization
requires that claim. The existing default has not changed: slower refresh saves
work at the cost of less frequent sensor updates and is a user choice.

Raw window reports, host counters, restoration receipt, metadata and the bounded
orchestrator are retained privately under
`~/.local/state/lumi/validation/20261202-kernel-abba/`. The source capture tool is
unchanged from the [baseline qualification](KERNEL_ACTIVITY_2026-12-02.md).
