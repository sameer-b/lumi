# Stored-image RGB thumbnail reference

`stored-thumbnails.json` captures the stable upload path's pre-JPEG RGB image:
clockwise source rotation, conversion to RGB, then Pillow 13.0.0's default
480×480 thumbnail. Sixteen deterministic RGBA source patterns cover tiny,
odd, tall/wide, mixed-axis and >4-million-pixel inputs. Four rotations yield
64 complete RGB hashes plus exact dimensions. Inputs have the same channel
formulas and source-byte SHA-256 check as the full-bitmap corpus. Capture ran
on 2026-12-05 outside the repository and touched no device/settings/service.

The native path now preserves Pillow's reduction gap of two. It uses bounded
integer RGB block reduction followed by bicubic sampling over the fractional
reduced source box. The box endpoints retain the reference float32 conversion,
and adaptive pass order still follows the reduced image's actual dimensions.
Every recorded thumbnail matches exactly. This replaces the image crate's
single-stage Catmull-Rom thumbnail operation.

`rust/resample/fixtures/rgb-reductions.json` independently qualifies the integer
step against 768 Pillow `Image.reduce` captures (seed 20261211). Factors 1–24,
partial right/bottom/corner blocks, tiny inputs and unequal factors are covered.
The native reciprocal uses the reference's float32-to-24-bit rounding. Tests
are entirely Rust, with no Python runtime or native expectation regeneration.
The Pillow compatibility notice includes the reduction implementation.

This establishes the captured RGB input to JPEG encoding. It does not establish
byte-identical JPEGs, every image decoder/color profile, or physical playback.
