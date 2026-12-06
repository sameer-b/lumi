# GIF disposal reference captures

These thirty synthetic, four-frame palette GIFs were generated with Pillow
13.0.0 on 2026-12-05. Each frame draws a 5x5 red, green, blue or yellow square
at (3*i, i) on palette index zero. Frame holds are 20, 30, 40 and 50 ms.
The filename lists the four frame disposal values: 1 retains the composited
canvas, 2 restores the frame region to background, and 3 restores the previous
canvas. Transparent cases mark palette index zero transparent. Opaque cases
use black. Pillow's optimization is enabled so frames may use local palettes
and cropped rectangles rather than full-canvas updates.

The original ten cases have 16x12 logical screens. Each also has two variants:
`colored-background` changes the logical-screen background palette index to 1;
`partial-first` extends the logical screen to 20x16 without changing the image
rectangles. These expose initial-canvas opacity, declared background handling
and restoration of pixels outside subsequent frame rectangles.

Each `.rgba` file concatenates all four composited frames captured by the
installed stable application's PySide6 QMovie decoder, using jumpToFrame in an
isolated offscreen QApplication and Format_RGBA8888. No service, panel, user
media or production settings were opened. `cases.json` inventories captures.
The Rust regression test consumes only committed bytes, without Python or Qt.

## Upload composition captures

The thirty `*-position.i420` files capture FFmpeg raw YUV420P output before
H.264 encoding, using the stable positioned-upload filter graph: one GIF pass,
source-sized scale, a centered overlay over a black 32x32 24-Hz canvas,
`eof_action=endall`, `setsar=1:1`, shortest output, and 24-fps output. The graph
runs with one filter thread. `upload-cases.json` records frame counts and the
currently unresolved maximum chroma error for each case.

The native streaming upload compositor matches frame selection and every luma
sample for all thirty cases. This exposed and fixed an opaque restore-previous
background error: FFmpeg restores the declared palette background where Qt's
full first opaque frame retains black. Preview and upload modes deliberately
keep those policies separate. Small even GIF sources are now converted before
positioning without incorrectly imposing the final H.264 frame minimum.

The initial implementation differed by up to eight chroma values in ordinary
opaque cases, fourteen for the colored-background restore, and thirty at
transparent edges. Native RGB-pair chroma conversion, vertical B=0/C=0.6
bicubic filtering, and mean-alpha composition over black reduce all thirty
cases to at most one chroma value, with exact luma/frame selection unchanged.
The row cache retains only filter support rather than full floating-point
planes. The current one-value bounds track residual fixed-point/scaler rounding;
exact color parity, scaled/odd-source behavior and physical playback remain open.
The older aligned-solid fixture's two-value bound remains unchanged.

Kernel parameters can be checked against the primary
[FFmpeg scaler implementation](https://github.com/FFmpeg/FFmpeg/blob/master/libswscale/utils.c).
Captures use the installed FFmpeg n9.1. No FFmpeg runtime or foreign codec library
was added to the native implementation.

## Odd and tiny source dimensions

Twenty-two additional GIF/I420 pairs in `odd-upload-cases.json` use 1x1, 1x2,
2x1, 2x2, 2x3, 3x2, 3x3, 15x13, 17x16, 16x17 and 31x29 canvases, each opaque
and transparent, with four colored patches and Keep/Background/Previous holds.
They use the same FFmpeg capture graph and one-pass timing as above. All 52
positioned cases have exact luma/frame selection and a one-value chroma bound.

Decoded source planes now carry ceil-divided chroma extents independently of
the encoder's even-size frame type. The scaler uses full horizontal chroma
filtering for odd-width RGB and shortened support for very small axes. This
avoids padding/distorting odd content to fit the encoder. An end-to-end 3x3 GIF
encodes and decodes as three valid 32x32 frames after rotation. These targeted
unscaled fixtures do not establish exact arbitrary-scale parity.

## Plain GIF upload captures

Eight `plain-*.gif` sources use the Keep and Previous disposal sequences,
opaque/transparent palettes and ordinary/colored backgrounds from the original
captures, with the logical-screen height extended to 16. `plain-*.i420` records
the stable plain-upload graph (`scale=16:16,setsar=1:1`, one pass, 24-fps output,
YUV420P before encoding), with four output frames each. Plain conversion
retains FFmpeg's white RGB for transparent pixels when dropping alpha; positioned
conversion instead blends over black. The native decoder now preserves those
mode-specific semantics. All eight cases have exact frame selection/luma and
at most one chroma-value difference. Qt preview captures remain unchanged.

The color fixes advanced the cache to rust-native-2; the later shared CFR
timing correction advances it to rust-native-3. Intact older outputs cannot
mask these fixes. A migration regression seeds a valid
old-version output and proves the current converter rebuilds it rather than
reusing it. Existing per-source fingerprint and output-integrity checks remain.
