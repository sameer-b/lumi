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
