# MPEG-4 Part 2 elementary reference

Synthetic testsrc2 sources; no personal media. Captured with the installed
FFmpeg/ffprobe independently of the Rust decoder. Twelve complete decoded
plane/timestamp records cover 96x80 I/P and I/P/B, FFmpeg and libxvid encoders,
H.263 and MPEG quantization, packed B-frame placeholders, and four 98x82
FFmpeg qpel/four-motion-vector cases requiring macroblock-padding crop.

Encoder template:

    ffmpeg -f lavfi -i testsrc2=size=96x80:rate=12 -frames:v 24 \
      -c:v mpeg4 -bf 2 -q:v 4 -mpeg_quant 1 -f m4v output.m4v

Vary `mpeg4`/`libxvid`, bf 0/2 and mpeg_quant 0/1. Crop cases use 98x82
and `-flags +qpel+mv4`. Reference pixels use `-fps_mode passthrough
-pix_fmt yuv420p -f rawvideo`; timestamps come from ffprobe decoded frames,
converted from its 1/1200000 time base to the source's 12 Hz VOP clock.
Every frame and the concatenated Y/U/V output have SHA-256 records.

The extra Xvid qpel/crop input is an explicit rejection fixture: baseline
Xvid qualifies, but a qpel/no-B mismatch remains unresolved. Interlaced,
sprite/GMC, alternate precision, odd visible sizes and other unqualified tools
are not support claims. Container timing/edit lists, CFR, positioning, previews
and application integration require separate qualification.
