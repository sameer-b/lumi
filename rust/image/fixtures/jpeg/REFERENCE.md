# Independent JPEG references

Captured outside the Rust implementation with Pillow 13.0.0, JPEG API 8.0,
libjpeg-turbo 3.2.0. No Python runtime is needed to execute the Rust tests.

`decode-reference.json` pins 360 input JPEGs and complete decoded RGB/RGBA
SHA-256 hashes: six dimensions (including one-pixel axes and odd sizes), two
deterministic patterns, baseline/progressive coding, RGB with three sampling
modes, grayscale, CMYK, and qualities 65/92/100. The previous image-crate JPEG
backend matched 140/360 RGB captures; the shared native decoder matches all
360 RGB and RGBA captures. Grayscale output retains its single-channel storage.

`encode-reference.json` records 16 deterministic RGB inputs (the generation
formula lives in the Rust test), source hashes, and complete JPEG hashes and
lengths for Pillow's quality=92 default 4:2:0 save. All 16 Rust encodings are
byte-identical, including 480-square and odd rectangular inputs.

`widget-reference.json` records 36 complete Pillow canvas hashes for six JPEG
variants, two placements/sizes, and asset/external-paste/external-composite
render paths. These tests run in lumi-renderer.

`error-reference.json` records exploratory damaged-input observations, **not a
claim of matching error acceptance**. Pillow rejects the baseline source with
its last two EOI bytes removed, but accepts that same entropy stream followed
by a COM/restart marker or an APP segment containing marker-looking bytes.
Across the 360 inputs, Pillow accepts 16 with EOI removed, while the previous
native image backend accepts all 360. The new decoder also tolerates some
truncated inputs. A blanket outer-EOI requirement would reject inputs Pillow
accepts, so it is intentionally not imposed. Exact malformed-input acceptance
remains unqualified; dimensions, output allocation, compressed input, scan and
codec workspace bounds are enforced independently. The malformed-input tests
check representative failures and resource limits, not complete Pillow parity.

Eight-bit JPEGs use libjpeg-turbo-rs 0.10.1 (Rust, std+simd, no C build).
Other precisions retain the prior image-crate decoder pending qualification.
