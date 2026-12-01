# ROM89 Face application latency — 2026-12-01

The user's target is application under five seconds. On the CachyOS host and
2.1-inch round 480×480 rev C / ROM89 panel, the final measured run applied all
nine built-in Faces twice: **18/18 completed under five seconds**, median
**4.501 s**, maximum **4.578 s**. Every response reported ready with the same
stored video playing. The original frozen user Face/settings were restored and
temporary library entries removed. This is protocol/API timing evidence; no
physical visual acknowledgment or camera inspection is inferred.

## Bottleneck and change

The original native transfer averaged about 7.97 seconds. Observed stage means
were ~2.007 s pre-data, 0.637 s writing colors, 2.007 s color drain, 0.301 s
mask-init, ~0.001 s writing the mask and 3.011 s post-mask. Rendering is a small
part of this latency; changing NumPy/Pillow alone cannot reach the target.

The size/firmware-gated responsive path retains the original two-second pre-data
settle and 300 ms mask-init guard. After the complete exact
`seq_png_init_sucess` color reply it requires a quiet 500 ms settle, then uses a
one-second post-mask window. Unknown firmware and explicit conservative mode
retain the original 2/2/0.3/3-second windows. Each frame qualifies independently;
missing/unrecognized replies keep full timing for that transfer. Error/noisy
replies require reconnect, including foreground EPROTO failures. No serial
settings, write chunking, packets, pixels or mask geometry change.

Foreground Face requests also get another queue turn before background clock
repair. Pending requests take priority over starting another periodic transfer.
This avoids an unnecessary second transfer between rapid selections, while
normal idle ticks and visible clock-boundary repair remain available.

## Measured runs

| Run | Requests | Median s | Maximum s | Under five seconds |
| --- | ---: | ---: | ---: | ---: |
| Original conservative timing, frozen active snapshot | 3 | 8.044 | 15.185 | 0/3 |
| Initial responsive snapshot probe | 3 | 4.421 | 4.447 | 3/3 |
| Intermediate cross-theme run, before queue refinement | 18 | 4.526 | 8.913 | 16/18 |
| Final per-frame qualification and foreground queue priority | 18 | 4.501 | 4.578 | 18/18 |

The first baseline and two intermediate requests include serialized background
work in their wall time. The initial sticky fallback prototype safely returned
to conservative timing after a missing ACK but did not resume acceleration; it
was replaced. The final design has no persistent optimistic state: every frame
must obtain its own exact known acknowledgment. Unknown replies do not authorize
shorter timing. Startup USB enumeration errors recovered before the reported
runs and are not relabeled as uninterrupted upgrades.

These measurements do not guarantee a five-second deadline during reconnect,
conservative fallback, cold start or another in-flight USB operation. Writes
remain serialized and accepted partial transfers are never cancelled. No
firmware-dependent delta protocol is assumed. Use
`lumi overlay --transfer-mode conservative` for original timing, or
`lumi overlay --transfer-mode auto` for the supported profile.

## Regression and reproduction

The source suite passed **475 tests**, one optional installed-wheel smoke skipped.
All **476 source-archive tests passed against the built wheel**, including real
staged installs and rollback. Coverage includes fragmented/unknown/missing/error
ACKs, bounded reply buffers/deadlines, hardware/profile gating, exact packet-byte
oracles, conservative fallback, foreground EPROTO reconnects and queue ordering.
Original render, mask-budget, persistence and GUI regressions still pass.

`tools/measure_apply_latency.py --samples 18 --all-builtins --output REPORT.json`
sends real overlays through the existing owner, using temporary aliases, then
restores the active snapshot and removes its entries. It does not open the USB
port itself, inspect pixels or wake an offline panel. Timing includes API queue
waits. Native reports, logs and prototype results are retained in the maintainer's
local validation directory. Long-duration visual/lifecycle validation remains in
issue #10; hosted Actions remains unavailable in #27. No official release is
published from this local evidence alone.
