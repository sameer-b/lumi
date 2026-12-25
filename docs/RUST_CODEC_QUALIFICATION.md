# Native codec qualification

The `lumi-media` codec path is under qualification. It is not yet a replacement
for the installed app's complete media conversion pipeline.

## Current implementation

- Native MPEG-4 Part 2 covers qualified AVI, MOV/MP4 and Matroska sources,
  including Xvid qpel/four-vector boundary behavior. Eighty-eight inputs pass
  440 complete comparisons and 24 native preview/cache/encode/decode combinations.
  The core covers 16 elementary streams / 378 frames; all 1,292 upstream unit
  tests pass. The added origin clamp keeps padded reference pixels intact and
  preserves upstream defaults outside ecosystem compatibility. Cache revision 15
  excludes older interpolation behavior. Missing Matroska durations, other tools/
  profiles, exact RGB preview, broader metadata and hardware remain gates.

- AV1 main-profile ten-bit input now preserves u16 source planes through the
  shared scheduler and transforms. Twenty-one IVF/WebM/Matroska/MP4 sources
  pass 126 complete independent decoded/timing/preparation comparisons,
  including film grain, hidden/show-existing frames and lossless gradients.
  Native preview/cache preparation and an isolated idle-window capture pass.
  Precision changes fail once; the eight-bit API does not silently quantize.
  See `rust/media/fixtures/av1-main10/REFERENCE.md`. HDR, other profiles/chroma,
  exact RGB preview color, broader metadata and physical playback remain gates.

- HEVC Main10 is integrated through an internal precision-preserving frame view,
  generic CFR scheduling, u16 container rotation and qualified final conversion.
  Ninety complete independent comparisons cover fifteen MP4/Matroska sources,
  including B/VFR, crop, edit trim, both sample-entry tags, true display matrices,
  odd-width positioning and dither. Native preview/cache preparation pass; HDR,
  exact RGB preview color, other profiles/metadata and physical playback remain
  gates. See `rust/media/fixtures/hevc-main10/REFERENCE.md`. Cache revision 7
  also excludes outputs affected by the corrected reordered-VFR MP4 durations.

- AV1 main-profile 8-bit 4:2:0 input now passes 100 independent complete
  comparisons across IVF, WebM, Matroska and MP4. The corpus includes hidden
  and show-existing frames, film grain, lossless/VFR input, CFR/preview,
  unequal-axis resizing and positioned composition. Packet/OBU/configuration
  bounds, a decoder picture-area limit, single-thread decoding, error fusion
  and deadlines guard the native safe-API integration. Native preview plus
  leased H.264 preparation pass for three combinations. Main10, other metadata
  and physical playback remain gates; see `rust/media/fixtures/av1/REFERENCE.md`.

- VP8 also accepts bounded WebM and Matroska tracks, with explicit codec and
  visibility metadata. Thirteen cases / 52 comparisons cover ordinary and VFR
  timing, hidden alt-ref packets, omitted durations, discarded audio and the
  Matroska document type. Missing-duration inference is limited to a short
  probe; unnecessary full timestamp sorting is avoided when AVC durations are
  already known. All new captures and existing AVC/GIF references pass. Broader
  container features and exact arbitrary color/scaling remain unqualified.

- VP8 IVF input now uses a pinned native decoder with bounded indexing and
  incremental packet reads. Twenty decoded/CFR/positioned/preview captures
  match independent FFmpeg planes exactly. A separate 63-packet sample has
  three hidden alt-ref updates and sixty displayed frames with exact pixels
  and timestamps. Truncation, oversized/changed metadata and malformed packet
  handling have regression checks. Preview and H.264 output paths use the same
  dispatcher; the file chooser includes IVF. Broader VP8 containers, odd or
  changing dimensions and physical playback remain open. Fixture provenance
  and resource limits are in `rust/media/fixtures/vp8/REFERENCE.md`.

- Shared lazy CFR selection now preserves previous-frame holds across PTS
  gaps and the reference EOF median. All existing AVC MP4/Matroska and GIF
  references still pass. Sources are mapped only when displayed and repeated
  preview frames share allocations. Conversion cache revision 3 excludes
  earlier outputs generated before the timing correction.

- AVC Matroska input is indexed natively, with bounded EBML headers, metadata,
  clusters and sample offsets; payloads stay in the source descriptor. The shared
  AVC decoder produces the same independently captured B-frame pixels. Five
  CFR/VFR and positioned captures match before encoding. The 24-fps positioned
  Matroska case yields 23 output frames under the reference graph, compared with
  24 for MP4: stored timestamp precision affects EOF, and the native path
  intentionally preserves that observed behavior. The initial adapter rejects
  lacing, transforms/encryption, invisible video blocks, codec delays, changing
  codec state, multiple enabled video tracks and unusual timestamp scales until
  separately qualified. These are remaining coverage gaps, not silently decoded
  approximations. See the Matroska notes in the reference-fixture document.

- Native movie previews preserve the existing 10-fps, 72-frame short loop with
  shared duplicate frames and bounded 520-pixel thumbnails. The first-frame
  poster and 10-fps loop match independent RGBA captures within three channel
  values; this does not establish arbitrary color/scaling equivalence. GIF
  previews preserve full composited frame sequences up to an explicit
  96-MiB/4096-frame bound, variable delays, finite/infinite repeats and the final
  frame. Qt timing/repeat observations are recorded in
  `rust/media/fixtures/GIF-PREVIEW-REFERENCE.md`. Hidden/minimized media does no
  animation rendering; superseded/closed decoder jobs stop between frames.

- Positioned AVC/GIF conversion streams into the native encoder and follows the
  reference black-canvas overlay's EOF, 24-Hz timestamps, crop/chroma alignment,
  scaling and mounting rotation. The 11 committed I420 references were recaptured
  independently with FFmpeg on 2026-12-04 and every reference file matched exactly.
  Rust timing/frame counts and unscaled planes match exactly. Scaled cases differ
  by at most three values per channel; positioned GIF conversion differs by at
  most two. These are bounded regression checks, not proof of exact scaling/color
  parity. Source fingerprints are checked even on converted-cache hits, and
  preparation finishes before the single upload request.
  Native video/GIF first-frame previews are connected to the same framing canvas.
  The AVC poster matches its independent RGBA capture within three channel values;
  arbitrary color metadata and broader animation/disposal cases remain gates.

- Positioned image composition now has a pure Rust bounded bicubic region
  sampler, stable integer offsets, paste/alpha semantics, circular clipping,
  and mounting rotation. All 48 captured composed RGBA fixtures and 41 additional
  resize/crop fixtures match Pillow 13 byte-for-byte, including arbitrary alpha
  and single-axis inputs. Circle masks match 69 reference odd/even/panel sizes.
  A huge-zoom test exercises visible-region sampling without allocating the
  conceptual enlarged image. The image path is now connected to a coalesced
  native media preview/canvas and leased apply, including stale-source rejection.
  Positioned video is connected separately below; animated previews and broader
  image/color cases remain open.

- Development CLI/desktop clients now use leased native conversion outputs for
  GIF and AVC MP4. Conversion runs outside the owner executor, and a lease spans
  preparation through upload. Tests cover cache reuse and failed-conversion
  isolation; this does not establish physical panel playback, arbitrary source
  codec compatibility, or scaled-pixel equivalence.

- H.264: `rusty_h264-encoder` 0.17.4, Constrained Baseline, I420, 24 fps,
  2.4 Mbps target. The scalar Rust path is selected explicitly; assembly and
  the crate's process-wide allocator feature are disabled.
- MP4: `mp4` 0.14.0, one AVC video track, no audio, explicit sync samples and
  one tick per frame at a 24 Hz track timescale.
- Encoding streams frames rather than collecting a whole source video. Output
  is limited to 512 MiB, encoding to 600 seconds, and sample tables to one
  million frames. The latter bounds metadata growth independently of compressed
  byte size and still permits over eleven hours at the output frame rate.
- Image upload: Rust decoders, clockwise rotation, aspect-preserving thumbnails
  without enlargement, JPEG quality 92 and 4:2:0 sampling. Thumbnail dimensions
  and unscaled rotation/BGRA buffers have captured Python reference fixtures.
- GIF prototype: one-pass streaming decode, fixed-size scaling, clockwise
  rotation, limited-range BT.601 conversion, and constant-rate frame selection.
  Its variable-delay regression fixture includes zero/10/20 ms delays and a
  long hold. The native and reference clips both produce 45 frames with the
  same color sequence; captured luma values agree within one byte. This does
  not yet qualify arbitrary GIF disposal/transparency or scaled pixels.
- Conversion cache: serialized leases, SHA-256 verification, atomic output and
  metadata publication, changed-source detection, 128-entry/512 MiB pruning,
  and failure cleanup. Native recipes have a separate key namespace so they
  cannot reuse old libx264 output during qualification.

Encoder configuration and implementation were checked in the upstream
[encoder source](https://github.com/remade-with-rust/rusty_h264) and the downloaded
crate sources. Dependency feature inspection confirms the codec route does not
enable `rusty_h264-accel` or `rusty_alloc`.

## Recorded independent check

On 2026-12-03, the qualification example generated a 48-frame moving gradient
at 480x480. The output was 62,369 bytes, with encoding taking 0.135 seconds on
the development machine. This is a synthetic correctness check, not a general
performance comparison.

FFprobe reported H.264 Constrained Baseline, yuv420p, 480x480, 24/1 fps,
48 frames, and a 2.000-second duration. FFmpeg decoded every frame without
reporting errors. The complete decoded I420 stream matched the Rust decoder's
output byte for byte using `cmp`.

Reproduce with a new empty output directory:

```sh
mkdir -p /tmp/lumi-codec-check
cargo run --release -p lumi-media --example qualify_encoder -- /tmp/lumi-codec-check/pattern.mp4
ffprobe -v error -select_streams v:0 \
  -show_entries stream=codec_name,profile,width,height,pix_fmt,avg_frame_rate,nb_frames \
  -show_entries format=duration,size -of json /tmp/lumi-codec-check/pattern.mp4
ffmpeg -v error -i /tmp/lumi-codec-check/pattern.mp4 -an \
  -pix_fmt yuv420p -f rawvideo /tmp/lumi-codec-check/pattern.ffmpeg-i420
cmp /tmp/lumi-codec-check/pattern.mp4.rust-i420 /tmp/lumi-codec-check/pattern.ffmpeg-i420
```

FFmpeg is used here only as an independent verification tool. The native
encoder and its unit tests do not execute FFmpeg or Python.

## Remaining gates

The native AVC input path now has committed synthetic High-profile/B-frame,
trimmed-edit, 5/24/30/60-fps, and variable-rate fixtures. Decoded pixels and
unscaled CFR selection match independently captured FFmpeg output byte for byte.
The VFR fixture caught and now guards against using decode-order durations for
presentation-order frames. MP4 inspection rejects fragmented/non-AVC input and
bounds input bytes, metadata, sample tables, offsets, and NAL sizes. Decoder
reference memory and presentation reordering are also bounded. `qualify_video`
converts an AVC MP4 offline without opening a panel. This qualifies the recorded
fixtures, not arbitrary AVC input or scaled-image equivalence.

- Decode and normalize current supported video inputs with bounded memory;
  broaden GIF disposal, transparency, timing, and malicious-input coverage.
- Preserve source timestamps, frame-rate conversion, crop/positioning,
  rotation, color conversion, conversion-cache leases, and metadata handling.
- Compare scaled image pixels and encoded-image appearance against reference
  fixtures. The current Catmull-Rom resampling path has not been declared
  pixel-equivalent to Pillow's complete reduction/resampling pipeline.
- Compare real clips and edge cases against the stable pipeline, including
  short/long durations, motion, high-detail sources, corrupt inputs and errors.
- Qualify the produced MP4 on the physical supported panel, including looping,
  overlay persistence, suspend/resume, and restore after service restart.

The complete media port is not finished until these gates pass.

## Shared RGBA sampler update (2026-12-05)

RGBA, YUV-plane and GIF-chroma sampling moved into lumi-resample without coupling
the renderer to media decoders. Existing codec fixtures pass after extraction.
396 new independent Pillow RGBA resize captures exposed an adaptive axis-order
case not covered by the earlier region fixtures; that ordering is corrected
without a full-source transpose allocation. Video-plane and GIF filters remain
unchanged. The correction changes positioned-image conversion semantics, so
conversion cache revision advanced to rust-native-4 and valid old versions 1–3
are explicitly excluded from reuse. Renderer image-widget parity has a separate
3,900-case corpus. Additional source decoders/color profiles and physical
playback still require qualification.

## Full-panel RGB sampler update (2026-12-05)

Full-panel bitmaps now share the qualified integer sampler using a direct RGB
source accessor. 384 independent complete BGRA captures pass exactly, including
odd/tiny/wide/tall sources, four rotations, both panel orientation corrections,
480×1920 output and >1920-pixel tile seams. Expected data comes from stable
`Device.show_image` with a fake LCD. The source is not copied to RGBA. This
closes the captured full-bitmap scaling gap while retaining the separate stored
thumbnail/JPEG, arbitrary decoder/color-profile and physical playback gates.

## Stored-image thumbnail update (2026-12-05)

64 independent pre-JPEG RGB captures now match exactly after rotation,
conversion, integer reduction and final bicubic sampling. Another 768 reduction
captures cover factor/remainder rounding. This closes the targeted thumbnail
pixel gap while preserving the distinct JPEG-encoding, decoder/profile and
physical display gates. Evidence and scope are recorded in
`rust/media/fixtures/STORED-THUMBNAIL-REFERENCE.md`.

## VP9 profile-zero input (2026-12-05)

IVF, WebM and Matroska VP9 now use a bounded native driver over pinned
`rusty_vp9` 0.3.0. 72 independent complete pixel/timing/CFR/position/preview
comparisons pass across lossy/lossless, hidden-superframe, show-existing and
VFR sources. Native preview, leased preparation and output decode pass for
three source/container combinations; an isolated real desktop window displayed
the public VP9 fixture. Per-packet/subframe geometry checks precede decoder
allocation and error paths latch without replay. No FFmpeg/Python runtime was
added. The dependency is Rust including its runtime-dispatched SIMD.

Higher profiles/bit depths, MP4 VP9, arbitrary input/color/scaling and physical
playback remain open. Corpus and bounds: `rust/media/fixtures/vp9/REFERENCE.md`.

## HEVC Main-profile source update (2026-12-05)

Bounded MP4 hvc1/hev1 and Matroska HEVC now use native Rust decoding. All 36
independent decode/timing/CFR/position/preview comparisons across B-frame,
trimmed, VFR and constant sources pass. Guard cases cover configuration
truncation/extent/layers, all four NAL length sizes and latched failures. Native
preview, leased H.264 output/decode and an isolated desktop capture pass.
The trim reference corrected HEVC packet durations; nearest Matroska default
durations preserve all older media corpora. Cache revision 5 avoids reusing
older timing results. No FFmpeg/Python runtime is introduced.

The driver qualifies only bounded fixed-size 8-bit 4:2:0 base-layer Main input.
Main10/HDR, non-output/multilayer pictures, other formats/scaling/metadata,
fragmented/raw input and physical playback remain gates. Evidence and exact
resource limits: `rust/media/fixtures/hevc/REFERENCE.md`.


## MPEG-4 Part 2 decoder foundation (2026-12-07 UTC)

`lumi-mpeg4` supplies a bounded elementary-packet decoder. It is not yet wired
into the app's container/CFR/preview paths. Twelve independent reference sources
compare all visible Y/U/V bytes and presentation timestamps exactly: 286 frames
cover FFmpeg and Xvid I/P/B, H.263/MPEG quantization, packed DivX placeholders,
and FFmpeg quarter-pixel/four-vector streams with macroblock-padding crop.
Fixtures and capture commands are in `rust/mpeg4/fixtures/REFERENCE.md`.

The upstream decoder's default mathematical IDCT differs from the reference.
A documented local compatibility copy adds the simple integer transform for
non-Xvid streams, while retaining upstream's integer VariantRc for Xvid.
Upstream defaults remain unchanged. The added transform retains FFmpeg's
LGPL attribution/full license; the original decoder retains MIT attribution.
The source-only vendor dependency pins oxideav-core 0.1.41 and is checked on
Rust 1.88; the project minimum is unchanged. All 1,292 upstream library tests
pass, including the fixture omitted from its crates.io archive and restored
from the matching upstream tag. See the vendor's LUMI-PATCHES.md for provenance.

The adapter preflights configuration dimensions/tools before reconstruction,
uses one decoder thread, bounds packets (16 MiB), total input (512 MiB), units
(one million), output frames (200,000), packet output (64 MiB) and elapsed time
(600 seconds). Errors close the instance. Packed uncoded placeholders are
skipped before they can create duplicate frames or alter references. Visible
planes are cropped from macroblock-padded buffers; timestamps must increase.

At this earlier checkpoint, Xvid quarter-pixel streams failed closed. The
later origin-bound qualification below resolves that measured mismatch.
Interlacing, sprites/GMC, alternate precision, data partitioning, scalability,
new prediction, changing geometry/timing and odd visible sizes are unqualified.
Container edit lists, VFR remapping, CFR, scaling/positioning, desktop preview,
media-cache integration, physical playback and performance remain separate
integration gates. This checkpoint does not claim full MPEG-4 support.

Workspace checks: 408 tests, strict all-target/all-feature Clippy, Rust 1.88.
Independent evidence: `/home/sam/dev/lumi-qualification-20261207/mpeg4/` contains
reference captures, adapter/upstream test logs, workspace checks and audit.
The existing application media dispatch and production owner are unchanged.


## MPEG-4 AVI integration (2026-12-07 UTC)

The decoder foundation above is now connected to bounded AVI indexing and the
shared media dispatcher. Seventeen synthetic sources cover FFmpeg/Xvid I/P/B,
H.263/MPEG quantization, four-vector/qpel FFmpeg crops, global codec setup,
fractional rate, single delayed frames and an audio-first stream. Seventeen raw
pixel/timing and 68 CFR/preview/scaled/positioned captures match completely.
Native first/animated previews and normal/positioned H.264 cache output pass
for five representative combinations. An isolated real-window Xvid capture was
inspected; it shows the synthetic video and overlay controls without starting a
panel owner. Missing-socket status is expected in that isolated profile.

AVI keeps a bounded packed-picture queue (four packets / 32 MiB), consumes one
coded picture per AVI slot, drops exhausted packed tails and releases the held
anchor. MPEG-4's explicit low-delay metadata selects AVI timestamp handling;
streams without it fail closed. Global setup is read after the 40-byte AVI
bitmap header even when biSize includes codec data. Other AVI paths retain their
existing behavior. Mislabeled VP8-as-Xvid packets fail once without replay.

AVI's clock starts at zero even when its first B-frame presentation is delayed.
CFR reproduces the reference's fixed-point PTS rescale and off-integer bias;
leading holds use the first picture. Positioning emits limited-range black
before the first visible picture. Existing relative-origin codec scheduling is
preserved. Capture commands use the original app's output -r conversion;
substituting an fps filter produces a different oracle and was corrected during
qualification. See fixtures/mpeg4-avi/REFERENCE.md for reproducible commands.

The app dependency notices now collect 338 files plus manifest, including the
vendored decoder's MIT notice and the added IDCT's full LGPL attribution.
MP4/Matroska MPEG-4, broader tools/profiles, exact RGB preview, physical playback,
controlled performance and final Python removal remain unfinished gates.


## MPEG-4 MOV/MP4 integration (2026-12-07 UTC)

Container identity is explicit in the shared movie metadata, so AVI zero-clock
handling stays separate from ISO BMFF composition timestamps. B-frame container
PTS survives decoder reordering; source metadata supplies duration/visibility and
edit clipping. The bounded esds parser distinguishes JPEG object type 0x6c from
MPEG-4 Visual 0x20, requires self-contained setup for the latter and bounds setup
to 64 KiB. Duplicate setup, malformed lengths and classification have tests.

Thirty-eight independent sources pass 38 complete decoded pixel/timing and 152
CFR/preview/scaled/positioned comparisons. Eight combinations additionally pass
first/animated preview, normal/positioned native H.264 preparation, cache reuse
and decode. Explicit matrices rotate the actual coded video; the initial nominal
rotate-tag fixtures were found to have identity matrices during window review
and replaced before qualification. The final isolated capture shows rotated
video with upright overlays and does not start a panel owner.

The Xvid corpus also exercises faulty composition timestamps. The qualified
best-effort selection tracks timestamp regressions and preserves repeated
terminal times; positioned framesync keeps the first picture at the repeated
time. Those records are retained with their decoder warnings, not rewritten
into artificially conforming streams. General malformed-input equivalence,
other profiles/tools and full color/metadata coverage remain gates.

Fixture provenance and exact capture commands are in
`rust/media/fixtures/mpeg4-movie/REFERENCE.md`. Native dependency versions and
license graph are unchanged from the AVI checkpoint (338 notice files).


## MPEG-4 Matroska integration (2026-12-07 UTC)

Seventeen synthetic inputs pass 85 complete pixel/timing and prepared-output
comparisons. Seven combinations pass first/animated preview, cached normal and
positioned H.264 preparation, reuse and decode; an isolated window capture was
inspected. Codec IDs SP/ASP/AP route to bounded native setup/packet decoding;
unqualified coding tools are still rejected by the adapter. WebM still rejects
MPEG-4, and a declared nonzero Matroska duration is required for this checkpoint.

MPEG-4 preserves actual Matroska track PTS, including positive start times.
Existing other-codec timeline normalization is unchanged. With no decode-clock
fallback, backward Xvid timestamps remain intact for the qualified CFR and
framesync paths. At an exact background tick, positioning presents the reached
picture before consuming a following regression; between ticks both events
occur before the next output. Per-frame independent composition hashes verify
that ordering without substituting a sorted or sanitized timeline.

AVI and timestamped-container scheduling are separate helpers. Matroska decoder
configuration is dispatched separately from the bounded cluster/index walk.
The existing MPEG-4 AVI and MOV/MP4 comparisons remain green. Full workspace:
419 tests; strict all-target/all-feature Clippy, Rust 1.88 and headless checks
pass. Dependency versions/notices are unchanged (338 files plus manifest).
Evidence is under `/home/sam/dev/lumi-qualification-20261207/mpeg4/` and capture
commands/limits are in `rust/media/fixtures/mpeg4-matroska/REFERENCE.md`.


## Xvid quarter-pixel boundary qualification (2026-12-07 UTC)

The mismatch was localized to luma prediction: three one-level differences in
one four-vector block propagated through P frames. Independent comparison of
20,000 integer-IDCT blocks and 1,024,000 quarter-pixel interpolation bytes ruled
out those numeric kernels. Replacing coded padding with visible-edge extension
made the result worse and was discarded outside the repository.

The reference clamps an 8x8 four-vector source origin to [-16, visible width/
height] while retaining the padded sample rectangle. At the visible maximum it
clears the fractional coordinate. Optional reference metadata now carries that
bound in ecosystem-compat mode; upstream default decoding is unchanged. The
behavior is recorded against FFmpeg commit
74e4393595cf2b5857f0da925c4e0dd74ea306e5. Updated NOTICE-FFmpeg retains full
attribution/license text; the 338-file notice collection includes the updated vendor attribution.

The expanded core corpus has 16 sources / 378 complete independent frames.
Four AVI, eight MOV/MP4 and four Matroska Xvid qpel/crop sources raise container
coverage to 88 inputs / 440 complete pixel/timing/CFR/preview/scale/position
comparisons. Twenty-four native first/animated-preview and normal/positioned
cache/encode/decode combinations pass, as does an inspected isolated native
window. Terminal regressing MOV/MP4 timestamps are preserved at decoder flush,
matching the reference's CFR/framesync behavior rather than rewriting them.

All 1,292 vendored decoder unit tests and 419 workspace tests pass. Strict
Clippy, Rust 1.88 and headless checks pass; dependency versions are unchanged.
Cache revision 15 invalidates older interpolation outputs. Validation helpers
using reference C were private independent oracles, not product source, build
requirements or runtime helpers. Runtime decoding and the fix remain Rust.
Evidence: `/home/sam/dev/lumi-qualification-20261207/mpeg4/qpel-*` and the
`xvid-qpel-*` investigation records.
