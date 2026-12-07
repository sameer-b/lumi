# Scaled video reference

`scaled-video-cases.json` contains 192 complete output SHA-256 captures from
FFmpeg n9.1, using the existing public synthetic codec fixtures. Each case pins
its source SHA-256, target dimensions, clockwise user rotation and output bytes.

Reference invocation:

```
ffmpeg -v error -i SOURCE -vf scale=W:H,setsar=1:1,ROTATION -r 24 -pix_fmt yuv420p -an -f rawvideo -
```

ROTATION is omitted for zero degrees, `transpose=1` for 90, `hflip,vflip`
for 180, and `transpose=2` for 270. Twelve sources cover AVC MP4/Matroska,
VP8 IVF/WebM, VP9 WebM/Matroska and HEVC MP4/Matroska, including B frames,
hidden references, VFR and an edit-list trim. Four target sizes and four
rotations exercise reduction, enlargement and unequal axis scaling.
The Rust test hashes decoded/prepared I420 before lossy output encoding.

These captures qualify the default chroma placement of these sources only.
Custom chroma locations, color conversion, high bit depth, filter cascades,
container rotation tags and physical panel playback need separate coverage.

## Positioned composition

`positioned-scale-cases.json` adds 64 independent complete I420 hashes for
eight AVC/HEVC/VP8/VP9 sources, four scales/offsets and two rotations. It uses
this legacy overlay graph, with a second `color=c=black:s=64x64:r=24` input:

```
[0:v]scale=SW:SH[fg];[1:v][fg]overlay=PX:PY:eof_action=endall,ROTATION,setsar=1:1
```

SW/SH truncate source dimensions times scale. PX/PY truncate centered placement
plus offsets; the 4:2:0 overlay then aligns placement to the chroma grid. Zero
rotation omits ROTATION; 90 degrees uses `transpose=1`. Output is 24-fps I420.
The Rust test compares complete bytes and SHA-256 after positioned composition,
including frame selection, clipping, black canvas and final rotation.
GIF color conversion and explicit chroma-location metadata remain separate.
