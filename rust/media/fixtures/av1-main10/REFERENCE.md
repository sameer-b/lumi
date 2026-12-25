# Native AV1 ten-bit pipeline qualification

These public synthetic clips were generated with FFmpeg n9.1/libaom-av1 on
2026-12-06. The tests are Rust and invoke no codec helper. Source SHA-256 and
expected complete output hashes come from independent FFmpeg/FFprobe captures.

Five sequences each have IVF, WebM, Matroska and MP4 variants (20 sources):

- basic: testsrc2, 64×64, 6 fps, one second.
- altref: testsrc2, 128×64, 24 fps, two seconds, CRF 30, lag 25, auto-alt-ref 1.
- lossless: six 64×64 raw ten-bit gradient frames at 6 fps, CRF 0 / zero bitrate,
  with samples `(x*97+y*137+plane*211+frame*73+(x*y%17)*31)%1024` per plane.
- vfr: 64×64 testsrc2 at 12 fps selecting 0/1/3/7/11 with VFR timing.
- grain: basic geometry/timing with aom-params film-grain-test=3.

All use yuv420p10le, libaom-av1, cpu-used 8 and one thread. Container variants
are codec-copy remuxes. A twenty-first source remuxes altref MP4 with a true
clockwise 90-degree display matrix (`-display_rotation -90` before input).
The native test explicitly asserts expected rotation before comparing pixels.

Each input has a complete decoded yuv420p10le hash using
`-noautorotate -fps_mode passthrough` and a displayed-PTS vector. Frame durations
are compared where FFprobe reports them; IVF omissions are not invented.
Five further complete hashes/byte counts use the same reference commands as
the [HEVC Main10 corpus](../hevc-main10/REFERENCE.md): native-size 24-fps output,
10-fps preview timing, unequal-axis resize plus user rotation, and two clipped
64×64 positioned outputs with scales 0.75/0.6 and offsets [-13.25,9.75]. This is
126 complete independent comparisons, including native hidden/show-existing
updates, film grain, VFR, precision-preserving gradients and actual rotation.

The decoder's default assembly features stay disabled; bitdepth_8 and bitdepth_16
are enabled for the safe Rust API. Native byte strides and checked row extents
are validated before extracting machine-endian u16 samples, each bounded to
1023. The precision view carries these owned planes through scheduling,
rotation and the qualified final sampler. Existing eight-bit extraction keeps
its direct byte-copy path. The eight-bit decoder API rejects ten-bit frames;
app preparation/preview uses the precision view. A mixed 8→10-bit IVF sequence
with fixed dimensions verifies that precision changes produce one latched
failure instead of mixed-format frames.

Three inputs also exercise actual first/animated preview and leased H.264
preparation, then decode output to check display geometry and frame counts.
An isolated real-window capture displays the grain WebM with owner startup
disabled. Qualification capture now waits for pending device/file/picker jobs
so a busy/dimmed window is not treated as final preview readiness.

Packet/container/OBU/configuration bounds, one-thread/frame-delay/picture-area
limits, the conservative 256-MiB reference/work estimate, deadlines, progress
bounds and fused errors remain active; see the [eight-bit AV1 corpus](../av1/REFERENCE.md).
The dependency versions/notices are unchanged, and native notice collection
still includes 334 files. Assembly/C codec helpers are not enabled.

This qualifies the captured 10-bit 4:2:0 main-profile domain. Other profiles,
12-bit/monochrome/other chroma, explicit color/chroma metadata, HDR tone mapping,
exact RGB preview color, changing geometry/precision, layered streams, cascaded
or extreme scaling, broader malformed-input fuzzing and physical playback
remain separate gates. Ten-bit AV1 support does not imply HDR support.
