# Synthetic AVC reference fixtures

These clips were generated locally from FFmpeg's `testsrc2`, contain no personal
media, and are distributed under the repository license. Tests read committed
bytes; they execute neither FFmpeg nor Python. FFmpeg is only the independent
fixture generator/decoder. Captured on 2026-12-04.

The 48x32 High-profile clips use CABAC and up to two B-frames. `.i420` files are
independently decoded, tightly packed Y/U/V planes in presentation order.

```sh
ffmpeg -f lavfi -i testsrc2=size=48x32:rate=12:duration=1 \
  -c:v libx264 -profile:v high -bf 2 -pix_fmt yuv420p avc-bframes.mp4
ffmpeg -i avc-bframes.mp4 -pix_fmt yuv420p -f rawvideo avc-bframes.i420
ffmpeg -ss 0.25 -i avc-bframes.mp4 -t 0.5 -c copy avc-edited.mp4
ffmpeg -i avc-edited.mp4 -pix_fmt yuv420p -fps_mode passthrough \
  -f rawvideo avc-edited.i420
```

The stream-copy edit intentionally retains reference/preroll packets and B-frame
reordering. Its resulting presentation duration is 0.75 seconds, rather than the
requested 0.5 seconds; the test follows the actual container edit and independent
decode, not the command's requested duration.

For rates 5, 24, 30, and 60, generate `avc-${rate}fps.mp4` with the same encoding
options and `testsrc2=size=48x32:rate=${rate}:duration=1`, then capture:

```sh
ffmpeg -i avc-${rate}fps.mp4 -r 24 -pix_fmt yuv420p \
  -f rawvideo avc-${rate}fps-cfr.i420
```

The variable-rate fixture uses a 24-fps source with this filter before encoding:

```sh
-vf 'select=not(mod(n\,3))+eq(n\,1)+eq(n\,7)' -fps_mode vfr
```

Decode `avc-vfr.mp4` with `-r 24` as above. This fixture catches confusing decode
sample durations with presentation durations when B-frames are present.

These are small targeted regression fixtures, not proof that arbitrary AVC,
other codecs/containers, color metadata, scaling, or physical-panel playback is
qualified. Frame-rate selection intentionally follows the stable legacy command,
including its drift thresholds and end-of-stream duplication behavior.
