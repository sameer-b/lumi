# JPEG MOV/MP4 references

Fifty-five synthetic sources, captured independently with FFmpeg/FFprobe n9.1.
Twenty-four remux the twelve AVI JPEG sources (four even/odd sizes, each in
4:2:0/4:2:2/4:4:4) to QuickTime MOV and MP4. MOV uses the `jpeg` sample entry;
MP4 uses `mp4v` with esds object type 0x6c (ISO/IEC 10918-1), not MPEG-4 Part 2
(object type 0x20). VFR, non-frame-aligned trim, audio-first and leading-empty-edit
variants exercise both containers. Twenty-three rotated sources include verified
90/180/270 display matrices, odd 4:2:2 dimensions and one 3072x1536 frame whose
4:4:4 intermediate exceeds four million pixels and uses bounded tiles.

JSON pins compressed source bytes, coded dimensions, sampling, actual display
matrix rotation, time base, all displayed PTS/durations, complete decoded component
hashes/lengths, and complete prepared output hashes. Raw decoding is captured
with -noautorotate and passthrough timestamps; preparation applies container
rotation. All 55 decoded/timing captures and 165 prepared comparisons match.

Preparation probes follow Lumi's filter paths: explicit scale to the oriented
source size with 24-fps output; scale=32:48,transpose=clock with 24-fps output;
and a 64-square black canvas with scale=.75 and truncated centered placement,
chroma-grid alignment and EOF endall. The large source uses scale=128:192 for
the second probe to stay within the qualified single-stage filter support.
The original tiny 32:48 reduction is explicitly tested as unsupported, rather
than silently using an approximate scaler or omitting JPEG range conversion.
Same-size source probes use the internal precision pipeline, not a claim that
arbitrary multi-megapixel output is a supported physical panel geometry.

A probe with no explicit scale negotiates 4:2:0 *before* transposing 4:2:2;
Lumi's explicit-scale path negotiates 4:4:4 first. That initially captured
no-filter probe does not describe the application's command. The corrected
references record their explicit filter. The native path reproduces the
intermediate 4:4:4 quantization and then the container rotation; directly
rotating asymmetric 4:2:2 planes would not match this pipeline.

Trimmed intra-only edits discard preroll and align the first retained sample to
the leading-empty-edit delay. Alignment is scoped to JPEG; existing AVC/HEVC/
AV1 edit behavior remains unchanged. Repeated/non-increasing visible JPEG PTS
are rejected rather than silently emitted in the wrong order.

An additional reference libx264 encode records positioned range/colorspace and
chroma metadata for every source. In the tested graph, subsampled JPEG inputs
retain center (including rotated 4:2:2), while pure 4:4:4 negotiates left. Native
baseline SPS output preserves those tags; normal uploads retain full-range/
BT.470BG/center metadata. Both left and center survive native re-import. These
are focused baseline VUI/range/phase checks, not general color-profile parity.

Scope excludes multi-field `mjpa`/`mjpb`, external/reused JPEG decoder tables,
complex/repeated edit programs, fragmented movies, other object types, broader
profiles and cascaded/extreme scaling. RGB/Lanczos preview and physical native
playback remain separate gates. Tests and runtime use no executable codec helper.
