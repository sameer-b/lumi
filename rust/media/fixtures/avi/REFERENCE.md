# AVI references

Independent FFmpeg n9.1/FFprobe captures, 2026-12-07. Twelve synthetic AVI inputs
pin complete compressed source and decoded yuv420p hashes, dimensions, PTS and
frame durations. Nine are one-second testsrc2 sequences at 64x48, with native
VP8/libvpx, VP9/libvpx-vp9 or AV1/libaom encodings, one thread, yuv420p:

- basic: 6 fps, video-only;
- audio: 6 fps, PCM sine audio mapped first (video stream 01), interleaved;
- fractional: 30000/1001 fps, video-only.

VPx encoders use deadline=best/cpu-used=0; AV1 uses cpu-used=6.
Three additional independently decoded variants of vp8-basic remove the optional
index, wrap packets in nested rec lists with odd-sized JUNK padding, or split
the packet sequence across AVI and AVIX RIFF forms. The index-presence flag is
cleared on these manually repacked variants. FFmpeg verifies each result rather
than assuming repacking preserves decoding/timing.

Each input also pins complete raw yuv420p output for 24-fps CFR, 10-fps preview
sampling, and 24-fps scale=32:48,setsar=1:1,transpose=clock. These 36 comparisons
include the reference EOF repetition behavior; output count is measured, not
assumed to be 24 for a nominal one-second source. Raw bytes are captured through
FFmpeg -map 0:v:0, passthrough for decoded captures, with no executable helper
used by the Rust tests or app. Fractional time bases are compared as exact
rational timestamps; native timescale 30000 uses PTS multiples of 1001.

Container implementation reference:
https://learn.microsoft.com/en-us/windows/win32/directshow/avi-riff-file-reference

Qualification scope: VP8, VP9 profile zero and eight-bit AV1 in tested AVI forms.
MJPEG, MPEG-4 Part 2, AVI H.264/HEVC, disabled/offset/fixed-sample video,
index-defined ordering, negative bitmap dimensions and other formats remain
explicit unsupported gates. Files are indexed by bounded physical packet order;
optional legacy/OpenDML indexes are not followed. The simulated split verifies
AVIX traversal, not a multi-gigabyte recording (input limit remains 512 MiB).
