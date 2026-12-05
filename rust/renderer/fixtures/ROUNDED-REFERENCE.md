# Rounded-fill geometry reference

`rounded-fill.json` records 2,096 SHA-256 masks captured with Pillow 13.0.0
ImageDraw.rounded_rectangle on 2026-12-05. Cases use all width/height pairs
1 through 16, six larger/asymmetric geometries (31x64, 64x31, 479x61, 61x479,
240x239 and 239x240), and radius 0, 1, 2, 3, 7, 15, 30 and 120. The box is
[0, 0, width-1, height-1], fill 255, on a zeroed L-mode image. This includes
joined corners, degenerate dimensions and radius clamping.

`plate-extents.json` records thirty RGBA SHA-256 captures on a transparent
32x32 image, fill (12,14,22,195). Six rectangles cover ordinary, clipped,
negative-origin, thin and tiny plates, each with five radii. The stable plate
widget draws the inclusive [x,y,x+w,y+h] box. Rust's plate/text-background/bar
track extents now preserve that right/bottom edge, while bar fill tiles retain
their width-by-height bounds.

The scanline algorithm matches all captured fills. A bounded fallback preserves
the previous geometric predicate for unusually large legacy radius values,
without allocating source-sized tables. Huge and negative geometry has a
separate resource/panic regression check. Rounded outlines and text placement
still need independent parity qualification.

Across the 34 stable Face captures, mean channel error fell from 1.13156/255
(after the source-over correction) to 1.06010/255. Only two masks are exact;
whole-Face parity remains an open gate. The scanline iteration optimization
preserves all 34 comparison reports exactly.

A same-host release-build check alternated five baseline/current runs, each
with one warm-up pass then 510 frames over the 17 Faces. Baseline 37d5380 median
was 0.7892 ms/frame; current median was 0.7882 ms/frame. Peak child RSS ranges
were 48,580–48,896 KiB and 48,584–48,760 KiB. These overlapping short-window
results show no material regression in this synthetic workload, not a claimed
speedup or measurement of owner/panel performance. The stable service was not
replaced or used for this benchmark.

`rounded-outline-one.json` adds 2,048 independent grayscale captures (fill 80,
outline 255, width 1) across sixteen widths/heights and eight radii. Exact
one-pixel borders follow the ellipse path instead of subtracting a shrunken
filled ellipse. The tiny 1x1 outlined pixel is painted even though Pillow's
unoutlined 1x1 filled ellipse is empty. Outline rows are allocated lazily only
for one-pixel borders; huge legacy geometry retains its bounded fallback.
All 2,048 captured bordered shapes match. Catalog baseline hashes changed only
for color-sunrise, maximal-command and minimal-focus after this independent
qualification; stable reference captures were not altered. Wider borders remain
a separate gate.

## Wider outline integration (2026-12-05)

`rounded-outlines-wide.json` adds 2,048 independent Pillow 13.0.0 grayscale
captures on a 64×64 canvas (seed 20261209). They vary clipping, odd/even and
thin geometry, radii 0–100, and outline widths 1–24. Native quarter/half ellipse
outlines and rectangle edges match every mask, including the reference's
outward vertical edges for degenerate outlined rectangles.

`text-widget-wide-borders.json` adds 720 independently rendered complete RGBA
text layouts. They cover widths 2/3/8/16, radii 0/3/11/50, multiple anchors,
clipped positions, transparent/partial/opaque backgrounds, empty text and
joined ellipse plates. These run forward and backward alongside the previous
650 captures with one renderer/cache, so dirty bounds and cache reuse are
checked too. The reference delegates radius-zero rectangles and fully joined
ellipses using fractional bounds truncated toward zero; other rounded corners
use rounded coordinates. The native text bounds now preserve that distinction.

Wider borders paint a bounded temporary layer on cache misses, then composite
once; cache hits reuse their tile. Dirty bounds include possible edge extension
from thick outlined thin shapes. The existing bounded fallback remains for
legacy geometry outside the exact helper's dimensions/width limits. This is
reference parity for the captured domain, not an exhaustive geometry proof.
