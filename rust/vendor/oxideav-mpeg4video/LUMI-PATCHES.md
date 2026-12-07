# Lumi decoder patch

Upstream: oxideav-mpeg4video 0.1.11 (MIT), crates.io source archive.
This vendored copy retains upstream source and license. Local changes:

- Add an explicit Simple integer IDCT choice; preserve all upstream defaults
  and VariantRc behavior. The added transform is translated from FFmpeg and
  covered by NOTICE-FFmpeg (LGPL-2.1-or-later). Lumi selects it for qualified
  non-Xvid streams and retains VariantRc for qualified Xvid streams.
- In ecosystem-compat mode, retain visible bounds as reference metadata and
  clamp four-vector quarter-pel block origins to the reference behavior. Keep
  padded coded pixels intact; at the visible maximum the fractional coordinate
  is cleared. Other transforms/default decode behavior remain unchanged.
  Reference: FFmpeg libavcodec/mpegvideo_motion.c at
  74e4393595cf2b5857f0da925c4e0dd74ea306e5 (n9.1).
- Omit the upstream benchmark target: this library-only copy does not vendor
  its benchmark program. All shipped Rust files participate in formatting checks.
- Forbid unsafe code in this compatibility copy.
- Add a setter for the next VOP transform without discarding references.
- Include the upstream registry test fixture omitted from the published crate:
  `tests/fixtures/mq_ipb_64x64.m4v`, fetched from upstream tag v0.1.11,
  SHA-256 `f455f3ee01d9c2b4efe5956b9855840593c13acbd90145a16319b255278d686f`.
- Declare Rust 1.88 and pin oxideav-core 0.1.41. Both compile on Rust 1.88;
  the upstream 1.95 declaration is not required by this source path.

This is a compatibility dependency, not an unconditional support claim for all
MPEG-4 tools/profiles. The bounded Lumi adapter controls input/header limits and
qualified features. Short headers, high precision and unqualified tools fail
closed. Rebase against upstream and repeat independent comparisons before any
upgrade. Do not modify the Cargo registry cache.
