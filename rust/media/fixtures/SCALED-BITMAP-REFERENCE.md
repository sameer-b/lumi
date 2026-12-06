# Full-panel scaled bitmap reference

`scaled-bitmaps.json` was captured on 2026-12-05 from the unchanged stable
`Device.show_image` path with Pillow 13.0.0. A fake LCD accepted the image;
portrait orientation and `image_to_BGRA` produced expected raw bytes without
opening a serial port. No owner, user settings or panel state changed.
The capture script remains outside the repository. Native tests are Rust.

Eight synthetic RGBA sources cover 1×1, odd/tall/wide sizes, 511×513 reduction
and 1001×3 mixed-axis resizing. The deterministic source-channel formulas and
source-byte SHA-256 establish input identity. Each source has four rotations,
six target shapes and both existing panel orientation corrections: 384 complete
BGRA hashes. Targets include 17×13, 32×48, 480×480, 480×1920 and 2049-pixel
axes that cross the sampler's tile boundary. Alpha is dropped before resizing,
as in the stable path. Every expected pixel hash matches without tolerance.

The native bitmap path now uses the shared integer bicubic sampler instead of
the image crate's Catmull-Rom implementation. RGB sources are borrowed directly
through the sampler's pixel accessor; no full-source RGBA copy is made. Visible
sampling tiles and the intermediate row cache retain their existing bounds.
Output/source geometry is checked before allocating resize output. Existing
RGBA resize, widget, GIF and video fixtures continue exercising their paths.

This does not qualify stored-image thumbnail reduction/JPEG encoding, every
input decoder/color profile, or physical playback. Those remain separate gates.
