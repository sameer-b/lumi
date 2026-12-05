# Candidate text backend reference

864 grayscale text masks were captured on 2026-12-05 with the installed stable
Pillow 13.0.0, FreeType 2.15.0 and Raqm layout. SHA-256 hashes and dimensions,
plus the font content hashes, are committed in cases.json. Inputs are all twelve
bundled font files, at 12/32/64 px, with twelve strings in file-default and named Regular styles covering telemetry,
clocks, kerning, ligatures, accents, combining marks, Hebrew and Arabic.
Named Regular instance indices and axis coordinates were independently read
from the bundled fonts. The candidate now discovers these values through the bounded Rust runtime
parser and compares them with the independent captured values. Mixed-direction
runs remain a separate gate.

The candidate safe Rust wrappers for system FreeType and HarfBuzz reproduce all
864 masks byte for byte. FreeType uses default hinted grayscale rendering;
HarfBuzz shapes at 26.6 pixel scale. A Rustybuzz prototype matched 429/432 but
rounding of scaled positions differed in three strings, so it was not selected
for this candidate. A separate 67-character Inter capture also matched exactly.

The test recomputes output hashes without Python. Capture scripts and initial
prototypes were kept outside the repository. The backend is qualification-only:
production fontdue rendering has not yet changed. Full Face parity, bidirectional runs, bounded caches and performance must be qualified
before integration. Third-party native libraries follow the dependency scope
in docs/RUST_PORT_PLAN.md; no Lumi-owned code here uses unsafe or Python.

These hashes deliberately detect library-version rendering drift. The host used
HarfBuzz 15.2.0 and FreeType 2.15.0; other library versions need qualification
rather than regenerating the expected hashes to accept a difference.

## Mixed-language extension

The suite now contains 948 masks. The added 84 captures use unmodified,
redistributable DejaVu Sans and Noto Sans Devanagari Regular fixtures at three
sizes. Both font files and their complete notices are committed under fonts/.
They are test assets, not additions to the application's font picker. These
cover visible Arabic/Hebrew/Devanagari glyphs, mixed Latin/RTL/Indic strings,
numbers, punctuation, combining marks and explicit bidi embedding/isolate
controls. Their font hashes are checked just like the twelve bundled fonts.

The previous single-run candidate failed 39 added cases. Rust Unicode bidi
resolution and script segmentation now feed explicitly directed HarfBuzz runs;
all 948 masks match. This is targeted coverage, not exhaustive Unicode layout
qualification. The candidate has bounded text/glyph/bitmap/mask/cache storage;
production integration and performance are still pending.

All 948 cases also compare the stable mask's bearing/baseline offset, needed for
clipped and fractionally anchored text. `text-mask-paint.rgba` stores 5,000
independent Pillow ImageDraw.bitmap pixel operations: destination RGBA (4 bytes),
ink RGBA (4), grayscale coverage (1), expected result (4). A fixed-seed capture
covers transparent, partial and opaque targets plus random inks and masks.
The Rust painter matches every record. This operation differs from source-over:
Pillow retains unpremultiplied ink RGB on a transparent target, then composites
the completed widget layer into the Face. The candidate's isolated integration
uses the same tested painter and still matches all 34 full Face captures.

A 949th case pins Orbitron Regular PERFORMANCE at 12 px. The full font matrix
exposed a one-unit 26.6 advance difference not covered by the original strings.
Safe subfont callbacks use bounded, owned advance values captured from the
local FreeType face only when they differ from HarfBuzz's OpenType values.
The callback owns no native face and the Font object retains its Send property.
All 949 mask dimensions, offsets and byte hashes match.
