# Stable renderer reference captures

These 34 transparent 480x480 RGBA layers and overlay masks were captured on
2026-12-05 from the unchanged Python Face/layout/widget implementation, using
Pillow 13.0.0 and Python 3.14.10. The installed stable application's Face and
font resolver modules were hash-compared with those source modules and match.
No owner, service, panel, personal configuration or media was opened.

Each of the 17 packaged Face documents is compiled with its default options,
then rendered with `DrawContext(480, datetime(2026, 11, 29, 14, 35), metrics,
fonts)`. Metrics are the stable application's `sample_metrics(False)` and
`sample_metrics(True)` values. The default font resolver was pinned to the
packaged `inter.ttf`, loaded with Pillow's ordinary TrueType configuration;
Face-specific asset fonts still use the unchanged stable resolver. The
manifest records the font, original Face, raw RGBA and mask SHA-256 values.
Masks are the stable `encode_mask` output from each layer's BGRA bytes with
the ordinary 65,000-run cap. PNGs preserve the original straight RGBA bytes.

Run the Rust-only gate from the repository root, passing a new output directory:

```sh
cargo run -p lumi-renderer --example compare_reference -- \
  src/lumi/face_data rust/renderer/fixtures/reference /tmp/lumi-reference-new
```

The gate verifies input hashes, demands one normal and one extreme capture for
every catalog Face, writes actual/difference images and masks plus a JSON
report, and exits unsuccessfully whenever any pixel or mask differs. It never
updates references. A failed comparison is an open parity gate, not a passing
test with a permissive tolerance. No Python, Qt or device is needed to rerun it.

At initial qualification, all 34 cases rendered but exact parity failed. Only
two masks matched exactly; mean absolute channel error was approximately
1.15982/255. Font rasterization, rounded geometry and compositing still require
work. Ordinary Rust snapshot tests protect the Rust baseline separately and
do not establish compatibility with these captures.
