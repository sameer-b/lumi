# MPEG-4 Part 2 elementary reference

Synthetic testsrc2 sources; no personal media. Captured with the installed
FFmpeg/ffprobe independently of the Rust decoder. Sixteen complete decoded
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

Four additional Xvid qpel/crop inputs now qualify after reproducing the
reference's four-vector block-origin clamp. This clamps the source origin at
the visible boundary while retaining padded reference pixels and clearing the
fractional coordinate at the maximum. The complete corpus has 16 sources and
378 independently captured frames. The former rejection case additionally
checks that supplied container timestamps do not alter the intrinsic VOP clock.

Interlaced, sprite/GMC, alternate precision, odd visible sizes and other
unqualified tools remain gates. Container timing/CFR/positioning are qualified
separately in the lumi-media fixture corpora.
