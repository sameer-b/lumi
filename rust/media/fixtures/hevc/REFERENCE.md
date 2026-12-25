# Native HEVC Main-profile qualification

These synthetic public fixtures were captured on 2026-12-05 from FFmpeg/libx265.
Expected source hashes, decoded I420 hashes, presentation timestamps/durations
and CFR/position/preview hashes come from independent FFmpeg/FFprobe output.
Capture scripts stay outside this repository; all native tests run as Rust.
No personal media, service, settings or physical device was used.

Nine sources produce 36 complete comparisons:

- `basic.mp4/.mkv`: testsrc2, 64×64, 6 fps, one second; ultrafast, no B frames.
- `bframes.mp4/.mkv`: testsrc2, 128×64, 24 fps, one second; medium, three B frames.
- `flat.mp4`: gray 64×64, 6 fps, one second; small access units for length tests.
- `hev1.mp4`: basic remuxed with the alternate `hev1` sample-entry tag.
- `trimmed.mp4`: packet-copy trim of the B-frame source (request: start 0.125,
  length 0.5 seconds). The actual output has presentation gaps and retained
  future packets; expected data records that output rather than assuming the
  request produced an exact half-second stream.
- `vfr.mp4/.mkv`: selected testsrc2 frames 0/1/3/7/11 at source rate 12 Hz,
  with VFR timing and no B frames.

Encodes use one frame thread, no pools/WPP, yuv420p and x265's error-only logging.
Matroska sources are codec-copy remuxes. An earlier 48×32 reference MP4 encoder
process crashed; that file was discarded and is absent from this corpus.
The replacement reference encoder runs completed successfully.

Each stream qualifies decoded pixels, PTS and durations, 24-fps native-size CFR,
centered composition on a 64×64 black canvas, and 10-fps preview. Reference
commands match the existing AVC/VP8/VP9 capture graphs. Per-frame and complete
hashes catch both pixel differences and repeated/omitted frames.

The trim capture caught a native duration error: presentation gaps must not
stretch HEVC packet durations. Matroska default durations also round to nearest
rather than truncate. The correction passes all pre-existing media corpora.
Conversion revision `rust-native-5` prevents reuse of earlier timing outputs;
valid revision 1/2/3/4 entries are explicitly tested as non-reusable.

Additional tests reject every truncated prefix of independently extracted
`basic-hvcc.bin`, oversized/inconsistent parameter arrays, invalid layers and
headers. Repacking the flat source with 1/2/3/4-byte NAL lengths preserves the
independently captured pixels. Read/header/deadline failures latch without
replaying packets. Three actual preview/leased AVC-preparation paths complete
and their encoded output decodes with the expected dimensions/frame counts.
A real isolated Media window successfully displayed the B-frame fixture.

The pinned `rusty_h265` and `rusty_h265-accel` 1.0.0 dependencies run without
C/FFI; default SIMD features are disabled. Lumi adds no unsafe implementation.
The accel archive omitted its license; the collector embeds the upstream root
license from its exact recorded VCS commit, with identity/hash verification.

Source containers retain the 512-MiB bound. The driver caps packets at 200,000,
packet bytes at 16 MiB, configuration at 256 KiB/64 NALs, and an access unit at
4,096 NALs/one picture. SPS validation precedes frame allocation: base layer,
8-bit 4:2:0, fixed coded dimensions ≤4096×2160, nonempty/even cropped output,
reference count ≤16 and a conservative 256-MiB decode-memory estimate. A second
decoder luma bound and 600-second deadline apply. Exceptions/panics become one
stream error; incomplete picture output is rejected rather than silently used.

This qualifies the recorded Main-profile domain. Main10/HDR, other chroma/bit
formats, non-output/multilayer pictures, changing sizes, raw Annex-B import,
arbitrary metadata/color/scaling, fragmented input and physical panel playback
remain separate gates. It does not complete the Rust port.
