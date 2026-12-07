# Unsigned 16-bit grayscale conversion

Six independently generated Pillow 13.0.0 images: 7x5 and 641x509, PNG and
little-/big-endian unsigned 16-bit TIFF. Values cycle through
0,1,127,128,254,255,256,257,511,32768,65535 at index `(x+3*y)%11`.
JSON pins source bytes, complete RGB/RGBA conversions, thumbnail dimensions and
RGB hashes, and complete quality-92 stored JPEG hashes. Stored images follow
Pillow convert('RGB'), thumbnail((480,480)) with defaults, then JPEG quality=92.

Pillow clips these integer grayscale intensities to 255; it does not normalize
the full 16-bit range. Qt's QImage RGBA8888 conversion instead scales the range.
The two PNG cases include independently captured Qt 6.12.1 RGBA hashes. Native preview
decoding preserves this distinct behavior; only render/upload paths use clipping.
Tests execute in Rust, with no Pillow or Qt process/runtime required.

This corpus qualifies opaque unsigned grayscale, not floating-point/signed TIFF,
16-bit transparency, every TIFF orientation/tag/compression, or all PNG modes.

Eighteen additional complete 64x64 Pillow canvas comparisons exercise these
six sources through asset, external-paste and external-composite widget paths,
resized to 43x31 and clipped at (-3,7), over an opaque (30,40,50) background.
