# Native VP8 IVF qualification

The five 48x32 IVF files were generated from FFmpeg n9.1's synthetic testsrc2
on 2026-12-05 with libvpx, 200 kbit/s, best deadline, cpu-used 0, keyframe
interval 12, no lookahead/alt-ref, at 5/24/30/60 fps. The VFR case selects
source frames 0, 1, 3, 7 and 11 from a 12-fps one-second input. No user media
or panel was used.

Each case includes independent FFmpeg raw YUV420P captures for decoded frames
(passthrough timing), plain 24-fps conversion at 48x32, a centered 48x32 overlay
on a black 64x64 24-Hz canvas with eof_action=endall/shortest, and the stable
10-fps/72-frame preview selection. Native output matches all twenty captures
byte for byte before H.264 encoding. The 24-fps source produces twelve preview
frames under the reference -r 10 CFR behavior, rather than an assumed ten.

The separate 96x64 two-second alt-ref case uses 30 fps, 100 kbit/s, keyframe
interval 60, best deadline/cpu-used 0, 25-frame lookahead, auto-alt-ref 1 and
two-pass encoding. Its 63 packets include three hidden reference frames.
`vp8-altref-decoded.i420` and `vp8-altref-pts.json` were captured with FFmpeg /
ffprobe and contain the sixty displayed frames and their actual timestamps.
Native pixels and timestamps match; hidden packets update references only.

IVF inspection reads bounded headers and retains packet offsets, not compressed
payloads. Limits are 512 MiB input, 200,000 packets, 16 MiB per packet and even
source dimensions up to 4096x2160. Display scaling, changing dimensions, other
IVF codecs and extended/versioned headers remain explicit unsupported cases.
Every truncated prefix of the small fixture is rejected; changed/truncated
packets terminate the decoder without replay. Malformed decoder panics become
errors. The pinned vp8-decoder 0.1.3 dependency has no runtime dependencies,
requires Rust 1.80 and supplies baseline SSE2/portable implementations. Its
MIT/Apache and required RFC reference-decoder BSD notice are retained by the
native notice collector. This is targeted integration qualification, not a
security audit or proof of all VP8 bitstreams.

A shared lazy CFR selector now preserves prior-frame duplication across gaps
and the reference median EOF hold. The VFR IVF case exposes this: the 24-fps
output is 29 frames, with source indices repeated 2, 3, 8, 8 and 8 times.
The selector maps a source only when it is displayed, shares repeated previews,
and keeps at most two pending source/mapped frames. Existing AVC MP4/Matroska
and GIF reference tests remain unchanged. Conversion cache revision 3 prevents
reuse of outputs generated before the timing correction.

IVF VP8 now previews and converts through the native client and H.264 encoder.
VP8 WebM/Matroska/MP4, odd VP8 dimensions, broader codecs/containers, exact
scaling/color parity and physical panel playback remain separate gates.
