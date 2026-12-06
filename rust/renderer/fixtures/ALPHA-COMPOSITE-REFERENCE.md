# Source-over pixel reference

`alpha-composite.rgba` contains 4,582 twelve-byte records:
`destination RGBA`, `source RGBA`, `expected output RGBA`.
Outputs were captured from Pillow 13.0.0 `Image.alpha_composite` on two 1x1
images on 2026-12-05. Inputs cover alpha 0, 1, 2, 15, 16, 127, 128, 254 and
255, six representative color combinations, plus 4,096 deterministic random
pairs (seed 20261205). The Rust test consumes only these bytes.

The original renderer quantized colors to eight-bit premultiplied RGBA, then
unpremultiplied. This irreversibly changed translucent source colors. Straight
RGBA with seven-bit fixed-point source-over matches every captured pair and
preserves transparent/opaque fast paths. The catalog hashes were deliberately
refreshed after this component-level correction; Python reference images and
masks were not changed.

Across 34 independently captured Face frames, mean absolute channel error fell
from 1.15982243 to 1.13155698 / 255. Eight cases have small increases (236–669
summed channel values per 921,600-channel frame); these reflect remaining
widget/text rasterization and composition differences. Only two masks are exact.
The full pixel gate still fails and the native renderer remains unqualified for
production replacement. This source-over fix does not establish whole-Face parity.
