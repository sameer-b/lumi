# Container rotation reference

The three MP4 files remux the existing public synthetic `avc-bframes.mp4`
without re-encoding, using FFmpeg n9.1 `-c copy -metadata:s:v:0 rotate=DEGREES`
for 90, 180 and 270 degrees. They preserve the source's AVC B-frame sequence.

`reference.json` contains twelve complete output SHA-256 captures made with
FFmpeg's default automatic container rotation, two target sizes (16×32 and
80×40), then zero or 90 degrees of user rotation, at 24 fps in I420. The graph
and hash format are documented in `../SCALED-VIDEO-REFERENCE.md`. Each entry
pins its remuxed source hash. The native test uses the real decoder and
transcode preparation pipeline, checking total output bytes and complete hash.

These are MP4 display-matrix cases, not coverage for arbitrary transforms,
Matroska projection metadata, other codecs' rotation metadata or real devices.
