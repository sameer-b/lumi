# Full Rust port plan

## Goal

Replace Lumi's Python application with a Rust application while preserving the
existing user-visible behavior. The finished product has no Lumi Python runtime,
Python installation, Python build scripts, or Python-owned tests. Keep the existing
settings, Faces, community bundles, USB protocol, and command workflows usable.

“Pure Rust” here means Lumi-owned application, GUI, service, command-line,
packaging, and test code is Rust. It does not mean rewriting the Linux kernel,
systemd, USB drivers, or third-party libraries. Media conversion is a special
gate: its current H.264 output must remain available, and a fully Rust-owned
replacement must be proven before removing the existing codec path. Do not claim
the port is complete while a Python or unqualified codec dependency remains.

## Current scope to preserve

The current source is about 19,000 Python lines across the GUI, service, panel
protocol, media, sensor, Face and diagnostics components, with 37 test modules.
Port the shipped behavior, not historical implementation details. The parity
inventory includes:

- The GUI: setup checks, media browser, video/image/GIF import and preview,
  orientation/crop, brightness and screen controls, Faces gallery, Face editor,
  sensor overlay editor, community catalog, settings, and visible operation
  feedback.
- Faces: current schemas and migrations, all built-ins, local overrides,
  fonts/licenses, bundled images, groups, variables, layout geometry, undo,
  keyboard editing, save/overwrite/apply, search, filters, favorites, tags,
  import/export, preview generation and community contributions.
- The local owner service, versioned Unix-socket API, exclusive panel ownership,
  operation queue, recovery logic, application timestamps, systemd user service,
  setup/doctor tools and safe backup/restore workflow.
- Device operations: discovery, USB/serial lifecycle, protocol packets, stored
  media, brightness/power, overlay colors and masks, timing, ACK parsing,
  reconnect behavior and conservative firmware fallbacks.
- Sensor sampling and status; diagnostics; caches and bounded resource use;
  CLI workflows; Arch package files; release provenance and rollback guidance.

## Compatibility rules

1. Keep existing Face JSON and `.lumiface` formats readable and writable. Do not
   require users to export or manually convert their libraries.
2. Keep `~/.config/lumi`, `~/.local/share/lumi`, saved media paths, tags,
   favorites, applied timestamps, and backup archives. Add explicit tested
   migrations only where a storage change is unavoidable.
3. Preserve existing CLI commands, exit codes and useful output. Document any
   intentional CLI change as a separate proposal; it is not part of this port.
4. Keep the service API compatible during the transition. The GUI and service
   must still have one owner for the physical panel.
5. Preserve panel packets, byte order, masks, refresh settings, reply deadlines,
   settle delays, recovery and fallback behavior. The port is not an opportunity
   to change undocumented device behavior.
6. Keep feature parity and reliability ahead of performance claims. Rust alone
   is not evidence of lower CPU, faster Face application or fewer failures.

## Proposed Rust boundaries

Choose the UI toolkit and crate versions in a short prototype, based on Linux
packaging, accessibility, input handling, image preview performance, font
control, and maintenance. The final desktop UI must be implemented in Rust; a
JavaScript/TypeScript application would not satisfy the all-Rust goal.

Organize the workspace around ownership boundaries rather than mirroring every
Python file:

- `lumi-format`: versioned settings, Face schemas, validation, import/export,
  safe resource limits and migrations.
- `lumi-render`: deterministic Face layout, font/image composition, clipping,
  overlay color/mask generation and preview output.
- `lumi-device`: protocol encoding/decoding, USB/serial session and conservative
  transfer/recovery behavior.
- `lumi-media`: media inspection, crop/scale/transcode, cache keys, upload data
  and durable user-selected inputs.
- `lumi-sensors`: provider sampling, timestamps, unavailable/stale states and
  bounded snapshots.
- `lumi-service`: single-owner process, local API, queue, status, persistence and
  shutdown behavior.
- `lumi-ui`: complete Rust GUI including gallery, editor, preview, setup and
  progress/errors.
- `lumi-cli`: current command surface, diagnostics, restore/backup and admin
  workflows.
- `lumi-app`: executable entry point and platform integration.

Crates can be combined if a thin workspace is simpler. Keep file formats and
IPC contracts documented and independent of the GUI toolkit.

## Phases and exit gates

### 0. Freeze and measure the reference

- Build an enumerated user-workflow matrix from the current README, CLI help,
  GUI tabs, schemas, release checks and tests.
- Preserve the current rc20 package, install, settings backup and working panel
  as the rollback/reference environment.
- Capture golden inputs/outputs for Face JSON, round previews, RGBA overlay
  buffers, masks, serialized packet bytes, media recipes, migrations and CLI
  behavior. Include every built-in Face and edge cases for time, absent/stale
  sensors, clipping, fonts, alpha, rotated media and missing assets.
- Record startup, idle/active CPU and RSS, preview/render time, Face apply time,
  frame counts, USB failures and recovery behavior on the supported ROM89 panel.

**Exit:** every current feature maps to a Rust implementation and a regression
check; reference artifacts are reproducible and contain no private media.

### 1. Prove the risky primitives

Build small Rust prototypes for the GUI/editor interactions, font rendering and
the H.264 media path. Test device/protocol access without taking ownership from
the production service. Decide which system APIs and libraries are acceptable
under the all-Rust requirement; reject a design that quietly keeps a Python
helper, web frontend, or unverified transcode fallback.

**Exit:** the chosen stack can reproduce representative Face pixels and protocol
bytes, package on the target distribution, and meet the same media output
requirements. If exact font rasterization or H.264 output cannot be matched,
resolve that before porting the rest of the UI.

### 2. Port formats and Face engine

- Implement schema types, migrations, validation, round-trip bundles, asset
  licensing metadata and path/resource checks.
- Implement deterministic layout, fonts, text plates, images, bars, masks,
  clipping and preview rendering.
- Keep reads/writes compatible with existing settings. Add no destructive
  migration and preserve unknown forward-compatible fields when safe.
- Build a fixture runner that renders each Face through Python and Rust and
  compares dimensions, mask bytes, pixels, colors, placements and serialized
  transfer payloads. Require exact output for protocol buffers and defined pixel
  equality for the renderer; exceptions need explicit review and screenshots.

**Exit:** all current Face files/bundles round-trip; all gallery previews render;
no lost layers/assets; reference output comparisons pass.

### 3. Port service, persistence and device access

- Implement atomic settings writes, config migration, locks, service lifecycle,
  API, queues, retries, progress and durable last-applied records.
- Port USB/serial detection, panel protocol and reply-aware timings without
  changing conservative waits. Keep a fake device for deterministic tests.
- During development, keep Python and Rust service instances isolated and never
  let both own the physical device. Add a guarded switch that stops one owner
  before the other starts.
- Prove startup, app close/reopen, panel wake/sleep, upload, reconnect and failure
  recovery with the simulated device before any live trial.

**Exit:** Rust service produces the same request results, protocol bytes,
settings changes and recovery behavior as the reference; exactly one owner is
enforced.

### 4. Port sensors and media

- Reproduce CPU/GPU frequency, temperature, CPU/memory load and sensor-age
  behavior with documented provider precedence and unavailable placeholders.
- Reproduce image/GIF/video inspection, crop, orientation, scaling, masks,
  transcode parameters, cache behavior and upload bytes.
- Prove the H.264 encoder/decoder path against existing samples and the panel.
  If the strict Rust-only codec gate cannot be met, stop and revise the design
  before declaring a complete port; do not silently drop video/GIF support.

**Exit:** sensor snapshots and media output match required behavior; old user
media still plays; cache/resource limits and error feedback are retained.

### 5. Rebuild the complete GUI and CLI in Rust

- Recreate every GUI workflow listed above, including Face gallery search and
  filters, selected-Face preview, canvas editing, palettes, fonts, groups,
  keyboard controls, undo/redo, save in place, overwrite protection, and
  queued/applying/error/retry feedback.
- Preserve the distinction between a local preview and a successfully applied
  Face. Keep application timestamps and progress understandable.
- Recreate media browsing/upload, sensor configuration, setup/doctor, settings,
  community gallery and all supported CLI operations.
- Check keyboard-only usage, accessible labels, scaling, localization readiness,
  high-DPI behavior, focus, drag/drop and screen-reader names.

**Exit:** feature-by-feature acceptance with a user workflow checklist; no GUI
or CLI path is omitted or replaced with “coming soon.”

### 6. Remove Python and complete packaging

Current maintenance migration checkpoints (Dec 7):

- [x] Native source audit, dependency notices and preview checksum/provenance tooling.
- [x] Native formatting/static-check runner and offline community catalog generation.
- [x] Native setup backup/restore, private installation and rollback; source bootstrap delegates to Rust.
- [x] Native finite-soak report and streaming filtered-USB report analysis with independent complete-reference fixtures.
- [x] Isolated Arch alpha 11 build: 428 tests, exact renderer gates and offline staging/rollback.
- [ ] Port remaining capture/benchmark/theme-authoring/plotting maintenance tools; retain their bounded behavior and validation limits.
- [x] Native private uninstallation: owned unit/manual shutdown, preserved personal setup by default, explicit purge and compiler-free removal through an installed native executable.
- [x] Native release artifact/content/workflow migration: Rust assembler, exact raw committed source, embedded-resource/ELF/version/dependency gates and isolated real-artifact lifecycle tests. Publication remains blocked by remaining Python sources, final-version/full-parity and physical/CI gates.
- [ ] Remove Python source/metadata/tests/tooling and pass the source audit on an exact clean export.
- [ ] Qualify clean-system installation and native hardware/lifecycle behavior before production cutover.

- Port release preparation, static checks, backup/restore, tests and maintenance
  scripts to Rust or shell only where shell is the appropriate OS boundary.
- Remove `pyproject.toml`, Python package metadata, Python runtime dependencies,
  Python installer paths, obsolete venv migrations and Python docs once no user
  or supported package needs them.
- Rebuild the Arch package, launcher, user service, udev rule, licenses, backup
  utility and rollback behavior with no Python dependency.
- Audit the source tree and package contents for Python scripts, pycache, wheels,
  venvs, Python shebangs and undocumented runtime helpers.

**Exit:** fresh supported Arch install works with no Python installed; package
integrity, service start, restore, update and rollback all pass.

### 7. Shadow qualification, staged release and cutover

- Run every former Python test as a Rust test or documented equivalent; retain
  real protocol/renderer golden tests and add malformed-input/property tests.
- Run static/security analysis, dependency/license review, reproducible builds,
  and Linux packaging checks.
- Compare benchmarks on the same host and panel; no regression in Face apply
  time, rendering output, idle resources, transfer failures or recovery.
- Use separate test installs and isolated config directories; never run two
  panel owners. Test backup/restore on a fresh user and confirm current user
  settings/media remain unchanged.
- Publish a clearly labeled preview package. Upgrade one local instance with
  rollback ready, exercise all existing workflows, then promote only after the
  same hardware and OS checks as the Python version.

**Exit:** full feature parity, user-data compatibility, clean install, native
upgrade/rollback and physical validation pass. Only then remove the Python
release from the supported update path.

## Release acceptance checklist

- [ ] Every current GUI, CLI, service, media, sensor, Face and device feature has
  an explicit Rust parity test and owner.
- [ ] All built-in, imported and user Faces open and export without loss.
- [ ] Preview and panel transfer payloads match the reference fixtures.
- [ ] All settings, saved media pointers, tags, favorites, timestamps and backup
  restore workflows survive upgrade unchanged.
- [ ] Only one service can access the panel; device timing/recovery is unchanged.
- [ ] Fresh install, update, rollback and uninstall pass on a clean supported
  Arch environment without Python.
- [ ] No Python code, interpreter, wheel, venv or Python build/test dependency
  remains in the shipped source, package or release process.
- [ ] Resource/performance measurements are no worse than the Python reference;
  improvements are claimed only when measured.
- [ ] Physical apply, media playback, suspend/resume, reboot and cold-start
  checks are recorded on supported hardware.

## Estimate and risks

The current implementation is roughly 19,000 Python lines and 37 test modules.
For one experienced systems/UI engineer, plan in the order of **6–12+ months**
for a full port, parity work, packaging and hardware qualification. A small team
can parallelize formats/rendering, device/media, and UI after the interfaces are
stable, but integration and physical validation remain serial gates.

Largest risks are exact text/font rendering parity, reproducing video/GIF
transcoding without Python or an unapproved non-Rust codec dependency, complete
GUI behavior/accessibility, sensor-provider differences, and missing edge-case
coverage in old tests. Rust will not by itself remove USB reply waits or fix
firmware limitations. The full rewrite should be treated as a multi-release
migration with rollback, not a single replacement commit.
