# Native AV1 qualification

These synthetic public clips were generated with FFmpeg n9.1/libaom-av1 on
2026-12-05. The reference JSON pins every source hash and independent expected
output; tests run entirely in Rust without invoking FFmpeg or Python.

Five sequences each have IVF, WebM, Matroska and MP4 variants (20 sources):

- basic: testsrc2, 64×64, 6 fps, one second, cpu-used 8, one thread.
- altref: testsrc2, 128×64, 24 fps, two seconds, cpu-used 6, CRF 30,
  lag-in-frames 25 and auto-alt-ref 1, one thread. Independent trace_headers
  output contains 22 hidden show_frame=0 frames and 22 show-existing frames.
- lossless: basic geometry/timing with CRF 0 and zero target bitrate.
- vfr: testsrc2 at 12 fps, selecting frames 0/1/3/7/11 with passthrough timing.
- grain: basic geometry/timing with aom-params film-grain-test=3.

All use yuv420p. The four container variants are codec-copy remuxes of each
IVF source. The rejected subdirectory contains one-frame 64×64 AV1 Main10 and
monochrome sources, used to verify clean rejection by the eight-bit decoder
view. Ten-bit app preparation is now separately qualified in `../av1-main10`;
monochrome remains unsupported.

Each accepted source has a complete decoded I420 hash and displayed timestamp
vector captured with `-fps_mode passthrough`. Four additional complete hashes
and byte counts cover native-size `-r 24`, preview `-r 10 -frames:v 72`, unequal
axis `scale=32:48,setsar=1:1,transpose=1 -r 24`, and a positioned 64×64 black
24-Hz canvas using the legacy scale/overlay=eof_action=endall graph. This is
100 independent complete comparisons, including hidden/reference updates,
film grain and VFR. Three source/container combinations also run the actual
native preview and leased H.264 preparation, then decode the result to check
geometry and frame count.

The pinned rusty_av1d 1.3.0 dependency disables default features and enables
bitdepth_8 and bitdepth_16; only the eight-bit path is exercised by this corpus. Its no-assembly build uses Rust decoding; Lumi calls the safe
Rust API and adds no owned unsafe implementation. Input is bounded to 512 MiB,
200,000 packets and 16 MiB per packet; each packet has at most 4,096 checked
low-overhead OBUs. Packet extents, eight-byte LEB128 lengths, forbidden/reserved
header bits, layer extensions and main-profile sequence tags are checked.
The final packet OBU may omit its length as allowed by the Matroska mapping.

Configuration records are bounded to 256 KiB and checked for marker/version,
8-bit 4:2:0 main profile, reserved fields and configuration-only OBU types.
Codec defaults with unspecified chroma location are qualified here; explicit
chroma-location values in configuration records remain rejected. Decoding uses
one thread, frame delay one and a picture-area limit checked by the dependency
before frame allocation. Fixed even output dimensions are ≤4096×2160, with a
conservative 48-byte-per-pixel reference/work estimate limited to 256 MiB.
There is a 600-second deadline and bounded retry/input progress. Decoder errors,
source read failures, output format/identity changes and panics latch one stream
failure. Tests exercise malformed headers/configuration, truncation, metadata
limits, unsupported formats, deadlines and late errors.

The decoder's BSD notices and the safe API's embedded MIT attribution are
included in native dependency notices, pinned to the published crate's source
commit. The whole upstream safe-API source is retained as notice evidence.
The atomig-macro archive omits its licenses; both are supplied from its pinned
source commit with identity/checksum validation.

This qualifies the captured domain. HDR, other profiles/chroma,
odd or changing sizes, explicit chroma/color metadata, arbitrary transforms,
fragmented MP4, Matroska lacing/encryption, malformed-input fuzzing, installation
and physical playback remain separate gates.

Mapping references: [AOM AV1-ISOBMFF §2.3](https://aomediacodec.github.io/av1-isobmff/)
and [Matroska V_AV1](https://www.matroska.org/technical/codec_specs.html#v_av1).
