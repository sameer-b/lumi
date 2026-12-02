# Kernel activity and package permission evidence

Recorded after the attended warm reboot on December 1 PST / December 2 UTC.
Installed Lumi remained rc18, owner PID 1165, with its original frozen Face and
media. No Face application, refresh-delay change or USB transfer experiment was
performed for this measurement.

## Actual kernel counters

`tools/measure_kernel_activity.py` opened private counting perf events on all
18 online CPUs. `sched:sched_wakeup` was filtered by the target `pid` field for
the 20 owner tasks present at capture start. It did not filter by `common_pid`,
which would identify the task emitting the event rather than the woken target.
See the kernel's [event/filter documentation](https://www.kernel.org/doc/html/latest/trace/events.html).

The second counter selected `power:cpu_idle` events with state 4294967295,
which identifies CPU idle exits in the
[power tracepoint documentation](https://docs.kernel.org/trace/events-power.html).
Counts are kernel events, not estimates from context switches or Python loop
iterations. No raw event payloads, other processes' names or ring-buffer trace
data were retained.

The capture ran **120.003 seconds** on `7.3.6-3-cachyos`:

| Measurement | Result | Scope |
| --- | --- | --- |
| Wakeups targeting captured owner tasks | 59,491, about 495.7/s | The 20 captured tasks; no new surviving tasks appeared |
| CPU idle exits | 1,221,487, about 10,178.8/s | All 18 CPUs, all host workloads |
| CPU package energy | 1,925.761184 J | RAPL package-0; no wrap observed |
| Mean CPU package power over the interval | 16.0476 W | Energy delta divided by elapsed time |

All counters ran for their full enabled interval (minimum running fraction 1.0).
Owner start identity and online CPU set remained unchanged. Private perf file
descriptors were closed and the root temporary script removed afterward. No
global tracer settings, power limits, permissions or kernel modules were changed
for this capture.

Transient/new owner tasks and sensor subprocesses are outside the selected
thread filter. CPU idle exits cannot all be attributed to Lumi. RAPL readings
represent the CPU package, including other workloads and profiling overhead;
they are **not wall-power readings or instantaneous power**. The
[powercap documentation](https://docs.kernel.org/power/powercap/powercap.html)
defines these zone energy counters and their ranges. This single window does
not establish an improvement or a controlled idle baseline. Independent
before/after and idle/wall-power work remains open.

The bounded standard-library tool is qualified on x86_64, accepts one positive
PID and at most ten minutes, creates its output exclusively with mode 0600 and
requires existing profiling/tracefs/RAPL permission. It does not invoke sudo or
change configuration. CPU-list, perf-record, ABI, energy-wrap and rejected-filter
descriptor-cleanup cases are covered by four tests. Complete archive regression
and static results are recorded in the audit PR.

## Candidate USB access on the connected panel

After the kernel capture finished, the candidate rule's exact checksum was
verified. One identified awake panel (1d6b:0121, serial 20080411) was selected
through sysfs, with serial node `/dev/ttyACM0` and raw USB node
`/dev/bus/usb/005/006`. ModemManager was inactive; the user's Wayland seat was
active. No other device was triggered.

The legacy rule was temporarily backed up and excluded, and the candidate
70-prefixed rules were installed briefly. Rules were reloaded and `change`
events processed only for those two targets. Both nodes changed from 0666 to
**0660**, received explicit **user 1000 read/write ACLs**, and passed `os.access`
checks running as that user. The `other` permission bits were zero; existing
uucp group access remained.
No serial port was opened and no USB reset or display command was sent by the
permission checker. This qualifies active-session access, not communication
from a newly installed package owner.

The original rule bytes, node modes and ACLs were restored and verified, and
the temporary rule was removed. `CURRENT_TAGS` matched the original values;
udev retained additional historical `TAGS`, which is recorded explicitly rather
than described as an identical device database. The original owner remained
ready, with the same Face/media and zero application-stage failures afterward.

Asleep/alternate identities, inactive-seat/headless policy and full private-to-
package migration remain unqualified. The working per-user installation and
package recipe/checksums were not changed. Deliberate hotplug recovery testing
remains deferred under the maintainer's scope decision.

Private raw counter output, owner snapshots, permission/rollback JSON, helper,
test/build logs and artifacts are under
`~/.local/state/lumi/validation/20261202-kernel-activity/`.
