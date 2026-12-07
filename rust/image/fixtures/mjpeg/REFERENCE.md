# Native MJPEG references

Twelve synthetic AVI files generated with FFmpeg n9.1, single-thread MJPEG at
quality 3 and 6 fps for one second. Sizes 64x48, 96x80 and 66x50 use testsrc2;
65x49 uses testsrc (RGB pattern) to retain true odd dimensions. Each size has
full-range yuvj420p, yuvj422p and yuvj444p variants. FFprobe verifies dimensions
and independently records AVI packet offsets/sizes. JSON pins source SHA-256,
complete decoded raw component bytes and lengths; 72 decoded frames match.
Component buffers crop MCU padding rather than assuming block-aligned dimensions.

Neither existing decoder's default IDCT matched all streams exactly (one-level
sample differences). The separate video IDCT matches all twelve streams;
still-image JPEGs retain their qualified Pillow integer-IDCT behavior.

Forty-eight complete passthrough-rate references use scale to original size,
32x48, 128x96 and 94x62 (odd original sizes use even ceil for the first target),
yuv420p output. Another 72 pipeline references cover 24-fps native/small/rotated
preparation and three positioned black-canvas transforms per file. The JSON
records geometry, output byte counts and complete hashes. Geometry follows
truncated source*scale and truncated centered origin plus offsets, with the
reference overlay's chroma-grid alignment. Rotation is a user operation after
scale, not unverified container rotation.

Important range behavior verified with verbose FFmpeg graph output: normal
scale/-pix_fmt yuv420p preserves full range. Positioned overlay negotiates a
limited-range foreground before composition over its black canvas. The native
pipeline preserves this distinction. Its positioned range conversion follows
FFmpeg **n9.1** swscale.c's range solver, not the changed master chroma-center
formula, and operates on horizontal intermediates before vertical rounding.

Native H.264 outputs have independently inspected full-range/BT.470BG/centered
chroma VUI for normal uploads, including cropped 94x62 output. Positioned output
keeps the existing limited-range metadata. FFprobe and FFmpeg decode all nine
sample outputs. These generated qualification outputs remain outside fixtures;
three pinned full-range outputs with independent decode/resize/position oracles
are in lumi-media/fixtures/full-range-avc.

Scope: eight-bit, single-scan baseline Huffman YCbCr packets with self-contained
quantization tables; AVI physical packet order and existing bounds. Progressive,
arithmetic, lossless, grayscale/CMYK, table reuse across packets, other sampling,
container rotation and other containers remain gates. Missing referenced quant
slots fail before the coefficient API can remap them to a different defined
slot. Header, packet, dimensions and coefficient geometry are bounded. Exact
acceptance of every damaged JPEG is not claimed. RGB preview/Lanczos parity and
native physical playback remain separate gates.

IDCT source/permission is pinned in ../../NOTICE-FFmpeg. All runtime and tests
execute in Rust; reference capture required no changes to user media/settings.
