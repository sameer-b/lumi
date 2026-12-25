# Native HEVC Main10 pipeline qualification

Fifteen public synthetic sources were generated with FFmpeg n9.1/libx265 on
2026-12-05. All tests are Rust; expected hashes/timestamps/durations were
captured independently with FFmpeg/FFprobe. No runtime codec helper is used.

Five sequences have MP4 (hvc1) and Matroska variants:

- basic: testsrc2, 64×64, 6 fps, one second.
- bframes: testsrc2, 128×64, 24 fps, one second, up to three B frames.
- crop: testsrc2, 96×80, 6 fps, exercising conformance-window crop from CTBs.
- vfr: 64×64 testsrc2 at 12 fps selecting frames 0/1/3/7/11, with B reordering.
- gradient: six 64×64 10-bit frames at 6 fps, losslessly encoded, with samples
  `(x*97+y*137+plane*211+frame*73+(x*y%17)*31)%1024`. Coordinates are per plane.

Encoding uses yuv420p10le, main10, pools=none, frame-threads=1, wpp=0,
bframes=3 and the libx265 default quality; gradient additionally uses lossless=1.
Matroska files are codec-copy remuxes. Other MP4 sources are a basic `hev1`
remux, B-frame copies with verified clockwise 90°/180°/270° display matrices,
and a B-frame copy trimmed with input `-ss 0.125` and output `-t 0.5`.
The actual edited presentation, not an assumed half-second frame count, is tested.

`reference.json` pins source SHA-256, coded/display dimensions, clockwise
rotation, time base, displayed PTS and frame durations. Complete decoded
`yuv420p10le` hashes use `-noautorotate -fps_mode passthrough`; tests require
native u16 planes and do not accept an eight-bit intermediate. Five further
complete output hashes/byte counts per source cover:

- Native display dimensions at `-r 24`, converting to yuv420p.
- Preview timing at `-r 10 -frames:v 72`, converting to yuv420p.
- `scale=32:48,setsar=1:1,transpose=1 -r 24`, converting to yuv420p.
- The legacy 64×64 black 24-Hz canvas/overlay=eof_action=endall graph with
  scale 0.75, offset [-13.25,9.75].
- The same graph at scale 0.6, including odd projected widths and clipping.

This is 90 independent complete comparisons. Scaling/rotation honor automatic
container orientation before user transforms. Native first-frame and animated
preview plus leased H.264 preparation are exercised for gradient MP4, cropped
Matroska and rotated MP4; encoded results are decoded to check geometry/counts.
The existing eight-bit decoder view rejects ten-bit frames once rather than
silently discarding precision. App preview/preparation uses the precision view.

Frame scheduling preserves the decoded plane type and maps only displayed
sources. Ten-bit rotation uses u16 planes. Quantization/dithering occurs in the
qualified sampler at the final resize/conversion, including conceptual clipped
coordinates and separate U/V phases. Existing eight-bit preparation retains its
original allocation path. Decoder geometry, bit-depth, reference-memory, NAL,
time/progress and fused-error guards remain active.

The reordered VFR source exposed a shared MP4 duration bug. For CTTS video with
multiple STTS runs, known presentation intervals now come from adjacent PTS;
the last sample retains its stored duration. A single STTS run remains fixed,
preserving edited CFR gaps. This matches the reference demuxer's conditional
behavior; existing codec/timing references remain regression checks. Cache
revision 7 excludes prior native conversions.

References: [FFmpeg n9.1 MOV demuxer, mov_update_sample_durations](https://github.com/FFmpeg/FFmpeg/blob/n9.1/libavformat/mov.c),
[HEVC corpus and decoder bounds](../hevc/REFERENCE.md),
[ten-bit plane sampler](../../../resample/fixtures/SWSCALE-REFERENCE.md).

These captures qualify ordinary 10-bit 4:2:0 HEVC preparation in the tested
containers. Other bit depths/chroma, interlaced/multilayer/non-output pictures,
custom color/chroma metadata, HDR tone mapping, exact RGB preview conversion,
cascaded/extreme projected scaling, broader malformed-input fuzzing and physical
panel playback remain separate gates. Main10 support does not imply HDR support.
