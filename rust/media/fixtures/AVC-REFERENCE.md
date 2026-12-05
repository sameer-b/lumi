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

## Positioned black-canvas captures

`positioned-video.json` supplies the geometry, panel size, mounting rotation and
expected frame count for 11 positioned AVC/GIF cases. Compute resized dimensions
as `max(1, trunc(source_dimension * scale))` and origin as
`trunc((panel - resized_dimension) / 2 + offset)`. Capture before encoding:

```sh
ffmpeg -i INPUT -f lavfi -i color=c=black:s=PANELxPANEL:r=24 \
  -filter_complex '[0:v]scale=WIDTH:HEIGHT[fg];[1:v][fg]overlay=X:Y:eof_action=endall,setsar=1:1' \
  -shortest -r 24 -pix_fmt yuv420p -an -f rawvideo OUTPUT.i420
```

For GIF put `-ignore_loop 1` before the source input. For clockwise 90/180/270
mounting rotation insert `transpose=1`, `transpose=1,transpose=1`, or `transpose=2`
after `overlay` and before `setsar`. All 11 files were independently recaptured
on 2026-12-04 and matched committed reference bytes. Native scaled comparisons
currently permit the explicit small channel deltas in the manifest; exact
scaling/color parity remains open.

`avc-poster.rgba` captures the first display frame of `avc-5fps.mp4` using
`ffmpeg -i avc-5fps.mp4 -frames:v 1 -pix_fmt rgba -f rawvideo avc-poster.rgba`.
The native limited-range BT.601 conversion matches within three channel values.

The short animated preview reference `avc-preview-10fps.rgba` uses
`ffmpeg -i avc-5fps.mp4 -r 10 -frames:v 72 -pix_fmt rgba -f rawvideo avc-preview-10fps.rgba`.
The one-second 5-fps source yields ten preview frames. Native frame selection
and counts match; limited-range RGB rounding remains bounded by three values.

## Matroska input captures

The `avc-*.mkv` sources are stream copies of the corresponding synthetic MP4
sources using `ffmpeg -i INPUT.mp4 -c copy OUTPUT.mkv`. Their AVC bytes are not
re-encoded. `avc-bframes.mkv` matches the existing raw B-frame decode reference.
For 5/24/30/60-fps and VFR inputs, `*-mkv-cfr.i420` captures `-r 24` raw I420.
`*-mkv-position.i420` uses the positioned black-canvas graph above with a 64x64
panel, 48x32 foreground and origin (8,16). These captures are independent FFmpeg
output before H.264 encoding; normal tests never run FFmpeg or Python.

The positioned 24-fps MKV case contains 23 frames (141,312 bytes), while the MP4
case contains 24. The legacy graph ends at the final presentation timestamp,
and Matroska's 1-ms stored timestamp precision affects this boundary. Tests
preserve actual reference selection rather than assuming identical containers
must produce identical loop lengths. Other Matroska features/codecs, arbitrary
color metadata and physical playback remain qualification gates.
