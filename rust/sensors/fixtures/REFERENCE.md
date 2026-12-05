# Temperature provider reference

These 768 fixtures were captured on 2026-12-05 from the unchanged stable
`LmSensorsSource._classify` and `NvidiaSource.poll`, with seed 20261210.
Capture scripts remain outside the repository; the native tests are Rust.
NVIDIA subprocess results were mocked during capture: no GPU query, physical
panel operation, owner change or settings write was performed.

The 512 lm-sensors inputs preserve JSON object order and exercise every CPU/GPU
chip substring, mixed-case adapters, a dual-classified chip, shuffled feature
preferences, multiple temperature inputs, numeric strings, booleans, out-of-range
values, malformed features and unavailable/non-finite readings. The 256 NVIDIA
inputs cover multiple/duplicate UUIDs, whitespace, unavailable values and first
valid GPU alias precedence. Tests check every key, value, unit and rate.

Expected rows retain the human-readable value/unit/rate triple followed by the
IEEE-754 binary64 value/rate bit patterns captured from the reference. Bitwise
comparison avoids introducing the JSON reader's decimal-rounding differences
into expected values. No tolerance or regenerated native expectations are used.

This corpus qualifies provider parsing/classification, not every driver's
output syntax or host hardware. Process deadlines/output bounds, live provider
subscription and fastest-core frequency have separate native tests.
