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

This module is currently qualification-only. Production plain/positioned video
hookup, decoder-specific chroma metadata, large-filter cascades and high-bit-depth
precision remain work. Passing plane fixtures does not establish complete media
pipeline, color-profile or physical playback parity.
