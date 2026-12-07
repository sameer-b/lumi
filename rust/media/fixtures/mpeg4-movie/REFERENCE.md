# MPEG-4 Part 2 MOV/MP4 references

Forty-six synthetic sources; no personal media. Independent FFmpeg/ffprobe
records retain source SHA-256, all decoded visible Y/U/V bytes, best-effort
presentation timestamps/durations and complete prepared-output hashes.

The sixteen base sources vary MOV/MP4, mpeg4/libxvid, bf 0/2 and mpeg_quant 0/1:

    ffmpeg -f lavfi -i testsrc2=size=96x80:rate=12 -frames:v 24 \
      -c:v mpeg4 -bf 2 -q:v 4 -mpeg_quant 1 output.mp4

Eight additional sources use 98x82 and `-flags +qpel+mv4` with mpeg4. Both
containers also cover variable timing, copied trimming, leading delay and an
audio-first track. The variable-rate source uses
`setpts=(N+floor(N/5))/(12*TB) -fps_mode vfr -enc_time_base 1/1200`.
Trimming uses `-ss 0.5 -t 1 -c copy`; leading delay uses `-itsoffset 0.75`.
Audio-first sources map an 8 kHz AAC sine track before copied source video.

Six sources contain actual 90/180/270-degree display matrices, patched in the
video tkhd's 16.16 matrix fields after stream-copying the base video. The four
linear coefficients for clockwise rotations are:

- 90: (0, 65536, -65536, 0)
- 180: (-65536, 0, 0, -65536)
- 270: (0, -65536, 65536, 0)

Capture verifies ffprobe's rotation against the intended value. Nominal rotate
metadata alone left identity matrices with this encoder and was replaced before
qualification. The Rust corpus asserts that six fixtures have nonzero rotation.
An isolated inspected desktop capture additionally checks the actual orientation.

Decoded plane capture uses `-noautorotate -fps_mode passthrough -pix_fmt yuv420p
-f rawvideo`; timestamps/durations come from decoded ffprobe frames. Prepared
captures permit native FFmpeg autorotation, explicit scale and output `-r`, as in
the original app (an fps filter is not interchangeable):

- cfr: same oriented dimensions, `-r 24 -fps_mode cfr`.
- scaled: `scale=64:48,transpose=clock`, `-r 24 -fps_mode cfr`.
- preview plane selection: `-r 10 -fps_mode cfr`, including autorotation.
- positioned: scale 0.75 onto a 64x64 black 24-Hz canvas, integer-centered
  `overlay=eof_action=endall,setsar=1:1`, `-shortest -r 24`.

All prepared captures use yuv420p/rawvideo; the exact filter is stored in JSON.
Positioned per-frame hashes expose the terminal repeated-PTS selection rule.
Some Xvid sources have malformed composition timestamps; the reference's
best-effort output can repeat a final timestamp and rawvideo logs that warning.
Those cases remain explicit, rather than silently sanitizing the input.

These 230 pre-encode comparisons are separate from ten native first/animated
preview and normal/positioned cache/encode/decode integration cases. Exact RGB
preview conversion, other tools/profiles, Matroska and physical playback remain
separate qualification gates.

Eight additional Xvid qpel/four-vector 98x82 cases cover both containers,
quantizers and B-frame choices. They exercise the visible-origin limit without
replacing coded padding. Some final held anchors regress their container PTS;
the reference passes those values through at flush, and they remain explicit in
the corpus. CFR/framesync comparisons include that terminal ordering.
