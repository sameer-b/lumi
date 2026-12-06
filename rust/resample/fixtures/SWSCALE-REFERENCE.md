# Fixed-point video-plane scaler qualification

These fixtures were captured outside the repository on 2026-12-05 from the
installed FFmpeg n9.1 default x86-64 scaler. Rust tests need no executable
helper or interpreter. No service, settings or physical panel was changed.

`swscale-gray.json` contains 231 complete grayscale resizes: eleven source
shapes (including tiny/odd/tall/wide), three deterministic pixel patterns and
seven target sizes. `swscale-yuv420.json` adds 168 complete I420 resizes with
independently specified left and centered horizontal chroma positions, even
source/target sizes and arbitrary/checkerboard plane values. Source-byte hashes
verify the generated inputs; expected output bytes come only from FFmpeg.

The native candidate matches all 399 complete outputs exactly. Additional
checks compare clipped/interior/final-row/single-pixel/empty regions against
those captured complete outputs, preserving global phases and row behavior.
Malformed geometry and an unqualified large-filter cascade fail before output
allocation. Intermediate sampled rows have a four-MiB cache bound.

The integer implementation retains 16-bit phase increments, default cubic
parameters, near-zero coefficient reduction, aligned border folding and error
carried through coefficient normalization. Horizontal samples retain seven
fractional bits. The reference's default x86 vertical path rounds products
separately; final luma/chroma rows use scalar accumulation. Matching only the
scalar C path initially differed in 110 grayscale cases by up to two values.
The Rust implementation reproduces these rounding rules without SIMD/unsafe
code, C linkage or an FFmpeg runtime dependency. The permission notice is in
`rust/resample/NOTICE-FFmpeg`.

The eight-bit sampler is integrated into plain and positioned native video;
complete codec-specific transcode/position references cover that hookup. Custom
chroma/color metadata, large-filter cascades and physical playback remain gates.

## Ten-bit source precision

`swscale-main10.json` adds 252 complete ten-bit-I420 to eight-bit-I420 captures:
six even source shapes × three patterns × two chroma phases × seven target
sizes. Source values are serialized as little-endian u16 and pinned by SHA-256.
The patterns are `(x*97+y*137+plane*211+(x*y%17)*31)%1024`, alternating 0/1023,
and constant Y/U/V values 1/513/1022. Each plane uses its own pixel coordinates.

The reference command reads raw `yuv420p10le`, applies
`scale=W:H:in_h_chr_pos=P:out_h_chr_pos=P`, and writes one `yuv420p` frame.
P is 0 for left chroma and 128 for centered chroma. Expected complete bytes
come from FFmpeg n9.1, independently of the Rust implementation.

The Rust ten-bit sampler retains precision until the final eight-bit output:
horizontal filtering shifts by nine, then vertical filtering and the reference's
8×8 ordered dither perform conversion. V has a three-pixel dither phase when
resized, while the unchanged-geometry conversion uses the common plane phase.
Single-coefficient vertical filters preserve the full intermediate precision;
the reference aligns these filters to one rather than two taps. The original
399 eight-bit/gray captures remain regression checks for that shared correction.

Every ten-bit capture additionally checks corner, interior, final-pixel and
empty visible regions against the independent complete bytes. Dither uses global
coordinates, so clipping retains phase. Sample values above 1023, malformed
regions and invalid luma/V-phase combinations are rejected. Sampled rows retain
the four-MiB cache bound and visible output is limited to 1920×1920.

The helper is now connected to native HEVC Main10 preparation and preview,
with complete codec-specific timing/plane references through scheduling,
rotation, resizing and positioned composition. AV1 high-bit-depth integration
and other profiles remain work. These plane fixtures alone do not qualify
HDR tone mapping, arbitrary color metadata, exact RGB preview color conversion
or physical playback.
