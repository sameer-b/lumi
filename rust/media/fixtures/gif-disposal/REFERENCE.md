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
