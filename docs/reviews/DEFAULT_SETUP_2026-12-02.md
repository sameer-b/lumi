# Personalized first-install defaults and restore rehearsal

## Delivered in rc20 source

- The current working Performance Face is the first-run/reset Face: Oxanium,
  neon green accent, 12-hour clock, fastest-core GHz at one decimal, CPU/GPU
  temperatures and CPU/RAM loads.
- Positions, shapes, independent text plates, colors, padding, radius and
  brightness 100% match the current working setup.
- Eight 480x480 RGBA render cases (hours 0, 11, 12, 23 with normal and extreme
  metrics) matched pixel-for-pixel against the current Face and options.
- A new install receives these defaults. A saved user configuration continues
  to win on upgrade. `lumi face defaults` reapplies the new Performance Face.
- No selected video or personal backup is present in repository sources or
  release artifacts. The backup utility creates a private archive containing
  the selected local media and settings for the owner's OS reinstall.

## Validation

- Focused defaults/Face/restore tests: 9 passed.
- Python 3.9 isolated core profile: 533 passed, 58 expected skips; CLI help,
  diagnostics, pip consistency and installed-module-origin checks passed.
- Python 3.11 isolated desktop profile: 590 passed, 1 expected skip; same
  installation and CLI checks passed.
- Rebuilt runtime payloads matched exactly on both interpreters (115 files).
- Static audit passed Python 3.9 syntax, Ruff and Bandit medium/high checks. Two
  existing B608 `nosec` notices in `gui.py` are informational and unchanged.
- Private archive restore rehearsal: 72 files / 3,852,033 bytes; all payload
  checksums matched and the local media path was relocated to the fresh home.
  `--check` did not write. The private archive itself is retained separately
  from the repository and package.

## Remaining

The updated recipe built successfully with `extra-x86_64-build` in a clean
official core/extra chroot: 590 passed, 1 expected skip. The package contains
the default Face, setup guide and both backup/restore scripts; a package listing
confirmed it contains no personal archive or video. `namcap` reported only the
known dynamic-import dependency notices and static `ffmpeg`/`systemd` dependency
notices; `checkpkg` was skipped because Lumi is not in the configured repos.
The existing installed rc19 remains intact pending the audited merge and
controlled native rc20 upgrade. Official Arch repository inclusion, hosted CI
restoration, and remaining physical lifecycle checks remain separate adoption
gates.
