# Local control API, version 1

The Qt-independent `PanelSession` owns a single `Device`. `ControlServer` runs
all session operations and overlay ticks on one thread. The GUI is a Qt adapter
over `ServiceClient`; CLI device commands use the same client. Python library
users can still use `Device` directly, but exclusive serial access prevents
sharing a panel already owned by the service.

The socket is `$XDG_RUNTIME_DIR/lumi/control.sock`, falling back to
`~/.cache/lumi/control.sock`. The parent must belong to the current user and be
private; the socket has mode 0600. A lifetime file lock prevents duplicate owners
from unlinking an active socket or opening hardware. No TCP port is used.

Each connection carries one UTF-8 JSON line:

```json
{"version": 1, "operation": "brightness", "params": {"level": 50}}
```

The server can stream progress lines (`event: "progress"`, `args: [stage, fraction]`)
before a final response (`ok: true, result: ...` or `ok: false, error: ...`). Every
response includes `version: 1`. Requests/responses have a 64 KiB limit.
There are at most 16 connection handlers, 32 queued operations, and 128 buffered
events per operation; slow clients lose old progress events, not the result.

Operations are explicitly allowlisted: `status`, `connect`, `brightness`,
`screen_on`, `screen_off`, `power_off`, `library`, `capacity`, `play`, `stop`,
`show_image`, `upload`, `delete`, `configure_overlay`, `apply_face`, and
`performance`. `ping` is a health
check that bypasses the device queue. `shutdown` acknowledges a stop request
without interrupting the current device operation. Only `screen_on` wakes a
deliberately powered-off panel. Offline overlay settings are persisted for the
next connection.

`apply_face` accepts `face_id` (for example `builtin:telemetry` or `user:my-clock`)
and optional `options` (`accent`, `frequency_unit`, and `sources`). The service
validates the definition and panel compatibility, prepares and sends the overlay,
then persists its definition snapshot and local options. Playback is untouched.
Offline selections are saved without waking a deliberately powered-off panel.
Non-transport failures attempt to restore the previous overlay/configuration;
transport failures use ordinary reconnect recovery rather than sending another
frame into a failed connection. Status includes `face_id` when a face is active.

`performance` takes no parameters and returns an in-memory measurement snapshot
(`schema_version: 1`), with process resources, bounded stage aggregates, and
counters. It runs on the owner queue without issuing device commands or changing
settings. It does not measure its own queue/operation duration. The CLI's
`lumi perf` connects directly and never starts a service. See
[performance measurement](PERFORMANCE.md) for interpretation and limitations.

`metrics` is a fast snapshot endpoint, like `ping`, bypassing the serial queue.
It accepts `keys` (at most 64 printable channel IDs, each at most 256 characters)
and returns `available` plus `samples` with value/unit/rate/text/history. History
is trimmed as needed to fit the message budget. A request leases only the needed
native providers for five seconds; it performs no serial operations, starts no
owner, and never waits for a native sensor command. Missing/warming/expired
samples remain absent. See [sensor scheduling](SENSORS.md).

Health replies include the owner process ID. Staged activation checks that this
ID matches systemd's MainPID and that its interpreter belongs to the selected
environment. New clients wait on the installation activation lock before
attaching/starting an owner; this lock is released during candidate preparation.

Client disconnection never cancels a partially sent device command. Mutating
requests are not retried after a timeout or an ambiguous disconnect. Inspect
state before retrying. Service shutdown finishes the current operation; pending
queued requests can disconnect and must not be assumed to have run.
Upload requests pin a read-only descriptor before acceptance, so unlinking or
atomically replacing a client's temporary/conversion file cannot invalidate an
accepted queued transfer. Inputs must be nonempty regular files of at most
512 MiB. Descriptors are released on completion, queue rejection, and shutdown
cancellation. The original client path is persisted rather than the temporary
`/proc/self/fd` path. Editing the same inode in place during a transfer remains
unsupported; producers should publish completed files by atomic replacement.
The user unit allows up to five minutes for shutdown before systemd forces exit.
`lumi service stop` waits up to five minutes for the socket to be removed after
cleanup. Uninstall uses this before removing a manually running owner's files.

Video conversion runs in the CLI/GUI client before `upload`; the service accepts
prepared panel-ready video. This keeps live overlays running while ffmpeg prepares
media. The actual serial upload is exclusive and temporarily pauses overlay writes.

The first startup resumes saved media and creates the overlay renderer. Subsequent
client attachments read the existing session without replaying media or opening
the port. Transport failures close the stale connection and schedule a retry
after five seconds, retaining the existing scoped USB-reset safeguards. Overlay
timing is scheduled after the previous completed transfer; firmware settle times
are unchanged. Simulated integration coverage does not establish physical panel
continuity; use the release checklist for that validation.

Since 0.2.0rc2, `performance` is a thread-safe read-only handler (like `metrics`),
accepts no parameters, and bypasses the serial operation queue. Snapshots include
approximate current owner metadata; fields may span a concurrent state change.
No device methods or configuration writes are called from that handler.

Status includes `last_applied` (null or `{schema_version: 1, kind, name,
applied_at, id?}`) and `activity_error`. The timestamp is timezone-aware ISO UTC;
GUI clients format it locally. Only successful explicit display operations write
`~/.config/lumi/application.json`; offline saves and automatic restoration do not.
Metadata errors are reported separately from a completed display operation.
Face options also accept `update_interval` (integer 2–60), shared backing shape
controls and schema-7 per-layer styling through Face definitions. Error text is
bounded to 2,048 characters so even Unicode failures fit the 64 KiB envelope.

`ping.capabilities` includes `shutdown_keep_display` on capable owners. Shutdown
accepts optional boolean `power_off` (default true). Explicit requests echo the
effective choice; the first accepted shutdown wins. `power_off: false` finishes
the active transfer and closes the serial owner without TURNOFF. New work is
rejected after acceptance. Installer handoffs require the ping PID to match
systemd MainPID; unsupported owners retain normal stop. SIGTERM/default shutdown
still power off unless an explicit handoff was already accepted.

Successful `apply_face` replies add `apply_timing` with nonnegative `queue_ms`,
`operation_ms` and optional `transfer_profile` (`responsive` or `conservative`).
These are measured on the owner, excluding reply delivery. Offline saves have
no transfer profile. Compatibility timing and queueing can exceed five seconds.

Metrics samples add optional `age_s` (nonnegative monotonic age in seconds, or
null when unknown) and `stale` (true after the effective provider period).
Metadata uses the same provider precedence and expiration as values; clocks are
sampled synchronously for snapshots. No new lease or lifetime is introduced.
Older clients ignore the fields, and new clients accept older responses without
these fields. Absent/expired samples remain absent.

Performance adds `recent_overlay_transfers`, an immutable-published list of at
most eight completed transfers with profile, reason, duration, ACK timing/byte
counts and four sanitized reply previews (48 characters each). Apply timing adds
optional `fallback_reason`. Reasons are `known_ack`, `missing_ack`,
`unrecognized_ack`, `manual_conservative`, or `unsupported_firmware`. These
in-memory diagnostics do not change serial deadlines or replace visual validation.
