# Native VP9 qualification

These public fixtures are synthetic FFmpeg/libvpx-vp9 clips generated outside
Lumi on 2026-12-05. Expected hashes/timestamps were captured independently with
FFmpeg/FFprobe, not produced by the native decoder. Capture scripts stay outside
the repository; all regression tests are Rust and invoke no codec helper.

Six sequences have IVF, WebM and Matroska variants (18 inputs):

- `basic`: testsrc2, 32×32, 6 fps, one second, lossy profile zero.
- `altref`: testsrc2, 128×64, 24 fps, two seconds, inter prediction.
- `hidden`: two-pass 100 kbps testsrc2, 128×64, 24 fps, two seconds,
  lag 25/auto-alt-ref; four indexed superframes contain hidden references.
- `lossless`: testsrc2, 48×32, 30 fps, half a second, lossless VP9.
- `repeat`: the basic keyframe followed by a slot-zero show-existing packet.
- `vfr`: basic packets with IVF timestamps 0/1/3/7/11/13 at time base 1/6.

Encoding used libvpx-vp9, one thread, cpu-used 4. Ordinary lossy sequences used
CRF 32 and zero target bitrate; hidden used two-pass 100 kbps and lossless used
`-lossless 1`. Containers were remuxed with codec copy. Each source hash is
pinned in `reference.json`.

Every source has an exact decoded I420 hash and presentation timestamp vector,
plus exact hashes/byte counts for 24-fps native-size CFR, positioned 64×64 black
canvas output and 10-fps preview. This is 72 independent complete comparisons.
The reference commands use passthrough decoded timing, `scale=w:h,setsar=1:1`
with `-r 24`, the existing black-canvas overlay graph with `-shortest -r 24`,
and `-r 10 -frames:v 72`, respectively. Placement is centered with the stable
integer origin; 128-pixel sources exercise clipping.

The pinned `rusty_vp9` 0.3.0 decoder has no dependencies or C build. Its third-party
Rust SIMD uses runtime detection; Lumi adds no unsafe implementation. Before
feeding it, native code validates every bounded superframe's uncompressed
header, profile, dimensions and entropy-header extent. Marker-looking suffixes
without matching index prefixes remain ordinary packets. Inputs are limited to
512 MiB, 200,000 packets, 16 MiB per packet, fixed even dimensions ≤4096×2160,
8-bit 4:2:0 profile zero and a 600-second decode deadline. No packet is queued
until all its subframes pass the geometry guard. Decoder panics/errors latch a
single stream failure, without retrying failed input.

Separate tests cover count/header/truncation/profile/dimension rejection and
read/header failures after indexing. Three container/sequence combinations
also run actual native preview plus leased H.264 preparation and decode the
output to check dimensions and frame count. A real isolated desktop capture of
`hidden.webm` displayed successfully; owner startup was disabled.

This qualifies the captured domain. Higher profiles/bit depths, odd/changing
sizes, MP4 VP9, lacing/encryption, arbitrary metadata/color/scaling and physical
panel playback remain separate gates. The upstream conformance claim is not a
substitute for Lumi's independent comparisons.
