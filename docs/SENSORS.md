# Shared sensor snapshots and scheduling

One owner-level `SensorHub` supplies independent per-frame snapshots to renderers
and normal GUI previews. Native provider calls run sequentially on one background
sampler, outside the serial queue. Snapshot readers hold only a short data lock;
they do not wait for subprocess completion. Changing layouts reuses provider
instances and recent data instead of rebuilding and priming all backends.

Only providers needed by the active layout or a live preview lease are scheduled.
For the panel alone, psutil is scheduled every ten seconds and lm-sensors/NVIDIA
every fifteen seconds. A visible preview temporarily uses two/five seconds,
respectively. Intervals run from completed polls, and one slow provider can
delay the next; these are not real-time promises. Five seconds after preview
demand stops, its faster sampling requirement expires. Missing optional tools
are not repeatedly invoked. Clock-only layouts start no native sampler.

Clock values are cheap wall-clock readings refreshed on snapshot access. A layout
using only `clock.time` and/or `clock.date` renders at minute or midnight
boundaries. Wall/timezone changes are detected independently of the monotonic
deadline. If a physical transfer crosses a visible boundary, the owner requests
a prompt follow-up after that transfer completes. Protocol waits are unchanged.

The owner generates each periodic frame only when ready; it never queues periodic
frames behind an in-flight transfer. Explicit GUI Face choices still coalesce to
the latest pending selection. Commands remain serially exclusive. The idle owner
checks once per second, and incoming queued operations wake it immediately.

Each provider retains at most 1024 valid channels; histories hold at most 120
fresh updates. Reads copy only requested samples. Failures/empty results remove
that provider's prior readings immediately, allowing other providers' automatic
fallbacks. Values older than twice their provider period (at least ten seconds)
are omitted. Newly requested or unavailable readings display placeholders while
sampling completes. A reader cannot mutate a later reader's snapshot.

The GUI fetches `metrics` snapshots in the background without starting a service
or running its own regular native polling. Requests bypass the device queue and
are bounded by the control-message limit; histories are shortened if necessary.
Explicit **Refresh available sensors** discovery remains a separate, occasional
read-only discovery operation. A stopped/unavailable owner yields preview
placeholders; the sample Faces gallery remains usable offline.

Provider durations and subprocess attempts are recorded by the thread-safe owner
performance recorder, whose process CPU totals include the sampler. Native poll
timeouts remain in effect; closing/powering off the owner stops its sampler.
Physical-session CPU, kernel wakeups, and soak evidence remain tracked in #10.

An explicit Face `update_interval` (2–60 seconds) raises the active provider's
polling period to at least that delay. Defaults retain the existing 10-second
native / 15-second external periods. Preview leases temporarily use their
normal 2-/5-second periods, and expire normally. A clock-only Face activates no
native providers. This reduces scheduled polling, not a measured power claim.

## Reading freshness

Open Faces → Live sensor status to inspect the selected Face's expanded source
bindings, including fallback channels for mapped sources. Each row shows its reading and age, “Delayed” after its provider's
expected interval, or “Waiting or unavailable” for absent/expired sources. Slow
explicit refresh delays set the expected interval too; valid 40-second-old data
from a 60-second provider is not mislabeled as delayed. Later providers retain
their existing precedence when keys overlap. Failed/expired data still disappears.

This opt-in view never starts an owner or issues USB operations. One asynchronous
request is in flight at a time. Polling pauses while hidden/minimized, drops
hidden responses, and stops on close. Viewing it temporarily requests faster
preview sampling; close it for steady-state resource measurements. Legacy owners
without age metadata remain supported and show “Freshness unavailable”.
