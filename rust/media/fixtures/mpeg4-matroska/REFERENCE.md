# MPEG-4 Part 2 Matroska references

Twenty-one synthetic sources, independently captured with FFmpeg/ffprobe; no
personal media. Source hashes, all decoded Y/U/V pixels, timestamps/durations
and complete prepared hashes are retained in reference.json.

Eight 96x80 sources vary mpeg4/libxvid, bf 0/2 and mpeg_quant 0/1:

    ffmpeg -f lavfi -i testsrc2=size=96x80:rate=12 -frames:v 24 \
      -c:v mpeg4 -bf 2 -q:v 4 -mpeg_quant 1 output.mkv

Four mpeg4 qpel/four-vector sources add 98x82 and `-flags +qpel+mv4`.
Other cases cover VFR (`setpts=(N+floor(N/5))/(12*TB)`, encoder time base
1/1200), 30000/1001 rate, copied leading delay, an audio-first AAC track and
single delayed output. Explicit track duration remains required; missing-duration
MPEG-4 Matroska inference is a separate gate.

Raw captures use `-noautorotate -fps_mode passthrough -pix_fmt yuv420p -f rawvideo`;
PTS and duration come from ffprobe decoded frames. MPEG-4 retains actual track
PTS, including the positive-start case. Existing other-codec Matroska timeline
normalization is unchanged.

Prepared references reproduce the original app's output-rate conversion:

- cfr: same-size explicit scale, `-r 24 -fps_mode cfr`.
- scaled: `scale=64:48,transpose=clock`, `-r 24 -fps_mode cfr`.
- preview plane selection: `-r 10 -fps_mode cfr`.
- positioned: scale 0.75 onto a centered 64x64 black 24-Hz canvas,
  `overlay=eof_action=endall,setsar=1:1`, `-shortest -r 24`.

Each prepared record includes its exact filter, dimensions, byte count and
SHA-256; positioned records additionally retain per-frame hashes. These are
105 complete pre-encode comparisons, separate from eight native preview/cache/
encode/decode combinations. Exact RGB preview conversion remains a broader gate.

The Xvid B-frame sources intentionally retain the reference's backwards PTS and
rawvideo warnings. Matroska has no decode-timestamp fallback here, so those PTS
are passed to CFR/framesync rather than replaced with AVI or MOV timing.
Framesync presents a regressing sequence differently when the preceding frame
lands exactly on a background tick; the per-frame positioned hashes cover that
ordering, including millisecond timestamp quantization.

The two Xvid records also contain independently composed frame hashes for
investigation/reproduction. Decode the raw frames, then feed them at 1 Hz through
the same positioning graph with rawvideo input and `-chroma_sample_location left`.
This removes timestamp selection from composition without changing chroma phase.
The primary reference hashes still come from the original Matroska source.

Four additional Xvid qpel/four-vector 98x82 cases cover the visible-origin
boundary fix under both quantizers and B-frame choices. Backward timestamps
are retained for the same independent CFR/positioning comparisons.
