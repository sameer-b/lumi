# Re-importing native full-range AVC

Three small MP4s produced from the synthetic MJPEG 4:2:0/4:2:2/4:4:4 sources by
the pinned rusty_h264-encoder 0.17.4 native path: scale 32x48, user rotate 90,
24 fps, baseline with full-range/BT.470BG/centered-chroma VUI added to the native
SPS. Source files are hash-pinned. Their expected decoded bytes and resize and
positioned output hashes are independent FFmpeg n9.1 captures, not native hashes.
FFprobe independently records pc color range and center chroma.

Nine complete comparisons check decoding, scale=32:48 at 24 fps and composition
over 64x64 black at scale 36x24/origin 14:20 with EOF endall. This verifies that
re-importing native full-range output retains its range/phase and that subsequent
positioning performs the foreground range conversion. No executable codec helper
is used by tests or the application. Other AVC profiles/color descriptions remain
outside this focused baseline VUI qualification.
