# Integer drawing reference

The drawing fixtures were captured from Pillow 13.0.0 on 2026-12-05 with
fixed seeds 20261205 (lines/polygons), 20261206 (ellipses) and 20261207 (joins).
Each expected SHA-256 covers a complete independent 64×64 single-channel mask.
The capture scripts ran outside the repository; tests are Rust and need no Python.

- 1,024 lines: fractional/clipped endpoints, repeated points, multi-segment
  paths and widths 0–12.
- 256 polygons: fractional/clipped vertices, concave and self-crossing paths.
- 2,048 ellipses: fill and widths 0–16, odd/even and degenerate dimensions,
  fractional/clipped bounds and overlapping outline sides.
- 1,024 curved joins: widths 1–24, repeated points and sharp/reflex turns.

`drawing.rs` preserves reference truncation, floating scanline intersections,
integer ellipse walks, pie clipping and curved-join gap coverage. Painting is
straight RGBA overwrite within a widget; compositing the completed widget is a
separate operation. The source acknowledgement is in `renderer/NOTICE-Pillow`.

The native renderer now uses these helpers for analog, arc and spark widgets.
`legacy-widget-cases.json` contains 768 complete independently rendered 64×64
RGBA layouts, captured with seed 20261208. Cases vary clock rates, face alpha
(including falsy legacy face values), radii, line widths, clipped centers,
gradient/solid arcs, track rings, positive/negative sweeps, history ranges,
filled sparklines and transparent/partial/opaque underlays. All hashes match.

Each widget first paints its own transparent layer with overwrite semantics,
then composites once. Arc gradients retain the reference's eight-point short
segment interpolation; sparklines use polygon fills and curved line joins.
An older native-only test incorrectly expected a green pixel at the exact peak
of a width-two sparkline. Independent reference inspection shows the blue fill
at that point and green one row below; both are now asserted.

The routines bound path length, coordinates, width and ellipse diameters. A
malformed-geometry test covers non-finite values, excessive dimensions and
width overflow. This corpus establishes targeted widget parity; unusual custom
layouts, wider text-plate borders and additional image formats remain gates.
