# Remaining issues and validation limits

The current requested software batch is implemented. These items remain visible
for the maintainer; none silently blocks local use or requires an approval prompt.

| Item | Evidence / impact | Current handling | Next validation |
| --- | --- | --- | --- |
| Hosted Actions disabled (#27) | Workflow dispatch returns HTTP 422 | Local installed-artifact tests, recorded exact-head merge exception, protection restoration; no official new release | Restore repository Actions, rerun the configured Python matrix before publishing |
| Physical lifecycle qualification (#10) | No recorded reboot/suspend/unplug/shutdown observation | Persistent owner, reconnect recovery, retained rollback; qualified previews | Follow HARDWARE_VALIDATION.md with someone able to inspect the panel |
| Native startup serial reenumeration | Initial EIO sometimes occurs during upgrade; automatic wake/reconnect restores media | Owner recovery; wait for ready plus media playing, not just API health | Observe cold boot and test supported hardware/firmware variants |
| Sub-five-second limit | Exact ROM89 replies qualify per frame; fallback, queues/startup may take longer | Honest elapsed-time feedback; conservative mode remains available | Controlled long physical run and additional firmware IDs |
| Blended fill opacity | Panel visibility mask does not provide general video alpha compositing | Per-widget RGBA preview plus explicit UI explanation | Establish firmware compositing capability before promising glass refraction |
| Power measurements | Scheduler/timer reductions are tested, kernel wakeups and wall power are not | Report actual scheduling changes and mixed-workload CPU/RSS separately | Controlled native before/after trials with identical media, Face and window state |
| Overlay deltas / write batching | Existing bitmap opcodes do not prove overlay support with video | Full-frame serialized transfers | Protocol evidence before implementation |

Future feature candidates, outside this completed batch: sensor freshness badges,
explicit Face categories/tags for third-party authors, keyboard layer reordering,
and optional retained-install pruning. These are backlog candidates, not automatic
promises to expand every maintenance run. The gallery's current categories are
computed from origin and expanded clock/performance roles; imports need no new
metadata. Selected missing features from EXECUTION_CHECKLIST.md are implemented.
