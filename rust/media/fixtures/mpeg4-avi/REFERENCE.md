# MPEG-4 Part 2 AVI integration references

Twenty-one synthetic testsrc2 sources, independently captured with FFmpeg and
ffprobe. No personal media. Source SHA-256, complete visible plane bytes,
best-effort presentation timestamps and preparation hashes are in reference.json.

Eight 96x80 sources vary mpeg4/libxvid, bf 0/2 and mpeg_quant 0/1:

    ffmpeg -f lavfi -i testsrc2=size=96x80:rate=12 -frames:v 24 \
      -c:v mpeg4 -bf 2 -q:v 4 -mpeg_quant 1 output.avi

Four mpeg4 sources add `-flags +qpel+mv4` and use 98x82 to exercise padded
macroblock cropping. Other cases cover single-frame immediate/delayed output,
`-flags +global_header`, 30000/1001 frame rate and an audio-first AVI track.
The audio-first case maps an 8 kHz PCM sine before the video stream.

Decoded plane capture uses `-fps_mode passthrough -pix_fmt yuv420p -f rawvideo`.
Timestamps use ffprobe `best_effort_timestamp` in its declared stream time base.
An absent terminal best-effort timestamp is continued by the preceding frame's
duration, matching the reference encoder's synthesized final output time.

Prepared references reproduce the app's **output `-r` conversion**, rather than
substituting an fps filter (the frame selection and EOF policy differ):

- cfr: explicit same-size scale, `-r 24 -fps_mode cfr`.
- scaled: `scale=64:48,transpose=clock`, `-r 24 -fps_mode cfr`.
- preview selection: `-r 10 -fps_mode cfr`; all per-frame hashes are retained.
- positioned: 64x64 black color source at 24 Hz, source scale 0.75, centered
  integer placement, `overlay=eof_action=endall,setsar=1:1`, `-shortest -r 24`.

All prepared plane captures use yuv420p/rawvideo. These are pre-encode pixel
comparisons, separate from the native H.264 cache/encode/decode integration test.
Exact RGB/Lanczos preview color remains a broader qualification gate.

The corpus exposes two important AVI behaviors: explicit zero-clock leading
holds and packed Xvid's deferred picture queue. A packed packet's second VOP is
not decoded until a later AVI slot; a queued tail with no remaining slot is
omitted before the final held anchor is flushed. Elementary stream handling
retains its separate semantics and references in rust/mpeg4/fixtures.

Four Xvid qpel/four-vector 98x82 cases cover the visible-origin boundary fix,
including both B-frame choices and quantizers. The expanded corpus has 105
complete raw/prepared comparisons and six native preview/cache combinations.
