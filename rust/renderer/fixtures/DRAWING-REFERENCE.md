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

These helpers are currently qualification-only (`cfg(test)`). Passing primitive
masks does not establish full analog/arc/spark widget parity. Production hookup
must additionally qualify widget geometry, gradients and layer composition.
