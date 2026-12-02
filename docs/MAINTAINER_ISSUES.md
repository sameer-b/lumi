# Remaining issues and validation limits

The current requested software batch is implemented. These items remain visible
for the maintainer; none silently blocks local use or requires an approval prompt.

| Item | Evidence / impact | Current handling | Next validation |
| --- | --- | --- | --- |
| Hosted Actions disabled (#27) | Workflow dispatch returns HTTP 422 | Local installed-artifact tests, recorded exact-head merge exception, protection restoration; no official new release | Restore repository Actions, rerun the configured Python matrix before publishing |
| Physical lifecycle qualification (#10) | Attended suspend visibly recovered with unchanged settings after a timeout/reset; about 22 seconds to first completed overlay. Warm reboot restored Face/media/settings with user-confirmed output; cold power-on pending; deliberate hotplug testing deferred | Preserve measured limitation and existing recovery guards; authorized reboot checker prepared | Retain resume-delay evidence; warm reboot is distinct from cold power-on. Hotplug testing is not a release gate |
| Native startup serial reenumeration | Earlier stop/TURNOFF could leave a stale awake port during immediate restart | Negotiated handoff passed three trials and the rc15→rc16 upgrade without that error; two panel power cycles also passed | Observe cold boot and test supported hardware/firmware variants |
| Sub-five-second limit | Exact ROM89 replies qualify per frame; fallback, queues/startup may take longer | Separate queue/execution timing and eight reply traces; two sampled slow transfers had zero ACK bytes for the full reply window; compatibility fallback remains | Drop-free HCD capture corroborated one absent ACK despite successful OUT completion; notification endpoint had EPROTO errors. Physical port/cable/firmware isolation and visual runs remain |
| Blended fill opacity | Panel visibility mask does not provide general video alpha compositing | Per-widget RGBA preview plus explicit UI explanation | Establish firmware compositing capability before promising glass refraction |
| Power measurements | Controlled 2/30/30/2 interval trial observed lower owner CPU and half the subprocess launches; RSS overlapped | Report short-window process measurements with natural-value/fallback variation; no power claim | Kernel wakeup/CPU-idle-exit and CPU-package energy baseline recorded; controlled idle/wall-power and before/after trials remain |
| Overlay deltas / write batching | Existing bitmap opcodes do not prove overlay support with video | Full-frame serialized transfers | Protocol evidence before implementation |
| Package-managed rollback | Global CLI still routes rollback to the private installer | Native migration retains explicit recovery files; use pacman or migration recovery instead | Add a package-aware command guard before wider distribution |
| Native package early boot | Active-seat native startup and fresh-process uucp permissions passed; the existing lingering manager has older groups | Active-seat ACLs work now; new group applies to fresh credentials | Verify native early boot after a normal manager restart/reboot, without claiming the earlier per-user boot result covers it |

Sensor freshness shipped in #42; protected cleanup in #44; local favorites/tags
and keyboard layer controls in #45. Future candidates include portable authored
categories/tags and optional organization sharing. These are backlog candidates,
not promises to expand every run. Current gallery categories still derive from
origin and expanded sensor roles. Local tags do not rewrite imported definitions.
