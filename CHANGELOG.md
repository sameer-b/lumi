# Changelog

## 0.2.0rc20 — ready-to-use performance defaults

- Start fresh installations with the maintainer's current clock/telemetry layout,
  Oxanium font, neon accent, 12-hour time, fastest-core GHz and per-text plates.
- Use 100% brightness by default and retain the current legacy readout positions.
- Keep existing settings and corruption-recovery behavior; reset defaults uses
  the same new Performance Face. Personal media remains outside public packages.
- Supply a standalone verified personal-setup restore utility for OS reinstalls.

## 0.2.0rc19 — package-aware installation commands

- Refuse private-environment install/rollback from a package-managed or
  unconfirmed system copy before installer state or service changes.
- Detect package ownership of the loaded module, including inheritance through
  a virtual environment; retain explicit private/source installer behavior.
- Direct missing-dependency and USB-permission remedies to the installation
  method actually in use, including packaged rules and headless credentials.

## 0.2.0rc18 — gallery organization and editor keyboard controls

- Favorite Faces, assign local tags and combine favorites/tag/category/search
  filters without applying a Face or rebuilding its thumbnails.
- Keep organization atomic, bounded and separate from shared Face definitions;
  preserve application progress when organization cannot be saved.
- Nudge selected layers on the canvas with arrows, use Shift for Snap spacing,
  Ctrl+Up/Down to reorder, and scoped undo/redo without stealing text-field keys.

## 0.2.0rc17 — safe installation cleanup and transfer diagnostics

- Preview or explicitly remove verified inactive environments with current,
  rollback, extra-retention and process-reference protection under install locks.
- Retain eight bounded transfer diagnostics with ACK byte/arrival/wait information
  and explicit missing/unrecognized/manual/unsupported fallback reasons.
- Keep serial packets, deadlines and conservative fallback unchanged.

## 0.2.0rc16 — sensor freshness diagnostics

- Add an opt-in live sensor status window with reading age, delayed samples and
  explicit missing/warming sources for the selected Face’s actual bindings.
- Poll owner snapshots asynchronously, with one bounded request in flight; pause
  when hidden/minimized, discard hidden replies and release workers when closed.
- Share additive age/stale metadata without extending sample lifetimes or changing
  overlay output, transport waits or default sensor scheduling.

## 0.2.0rc15 — display-preserving upgrades and honest timing

- Negotiate display-preserving shutdown with the identified systemd owner during
  upgrades; retain default power-off for ordinary stop/shutdown and legacy owners.
- Finish accepted transfers, reject new work after shutdown, and retain the first
  shutdown decision even when clients disconnect or send conflicting choices.
- Report per-Face queue/execution time and successful transfer profile in the
  API, completion banner and benchmark output. Serial timing remains unchanged.

## 0.2.0rc14 — Face collections and gallery discovery

- Add Sunrise, Lagoon and Confetti colorful Faces; Command and Festival
  maximalist dashboards; Paper and Focus minimalist clocks.
- Search names/descriptions/authors and filter built-ins, user Faces, clocks or
  performance layouts without rerendering thumbnails or applying a selection.
- Ctrl+F focuses search; Enter moves to results, where Enter applies a Face.
- Audit artwork for every bundled Face in release artifacts.

## 0.2.0rc13 — independent text styling and application history

- Give each text layer its own fill, opacity, padding, radius and border; shared
  settings remain available and older Face pixels remain unchanged.
- Persist successful applications and show their name and local timestamp.
- Configure refresh delays from 2–60 seconds in the gallery, editor and CLI;
  longer delays also reduce background sensor polling.
- Pause hidden/minimized preview timers, reuse compiled layouts and bound API
  error responses. Add repeatable static correctness/security checks.

## 0.2.0rc12 — reply-aware ROM89 overlay timing

- Recognize the complete color acknowledgment on 480×480 / 2.1-inch ROM89
  panels, retaining the two-second pre-data settle and bounded quiet guards.
- Unknown firmware and unfamiliar replies retain conservative timing;
  `lumi overlay --transfer-mode conservative` restores original windows.
- Packet content, mask limits, serialized owner access and reconnect behavior
  are retained. Physical latency evidence is recorded separately.

## 0.2.0rc11 — application feedback and in-place Face editing

- Prominent queued/applying feedback with elapsed time, an activity bar, terminal
  success/offline/error messages and retry of the exact failed selection.
- Save and Save and apply update user Faces in place, with atomic replacement,
  stale-editor checks and explicit Save a copy; package Faces remain protected.
- Edited defaults replace old per-Face style history while Save alone preserves
  the active panel snapshot. Render limits, asset integrity and attribution remain.

## 0.2.0rc10 — saved resource reliability and text rendering

- Persist original theme artwork when saving duplicates/editor copies or importing
  JSON, and freeze JSON font references so saved Faces survive catalog changes.
- Reject malformed asset kinds with normal validation errors.
- Reuse unchanged text tiles in the existing bounded layout cache, capturing text
  once per render to avoid sensor-update races. Frame pixels and masks match rc9
  across 4,320 deterministic cases; USB, refresh and configuration formats stay
  unchanged. See docs/reviews/2026-12-01.md for measured results and limits.

## 0.2.0rc9 — AM/PM time format picker

- Choose 12-hour time with AM/PM or 24-hour time in Faces and the editor.
  Longer clock text fits within the original clock width. Existing clocks retain
  24-hour time until changed. Per-Face choices persist and travel in exports.
- Schema 6 protects saved time preferences from older releases; CLI supports
  `--time-format 12h` and editor changes support undo/redo.

## 0.2.0rc8 — RGB Face collection

- Add Spectrum, Pulse and Arcade to the offline gallery, with original rainbow
  rims, neon colors and Inter, JetBrains Mono or Orbitron typography.
- Clock, fastest-core telemetry and CPU/memory meters use existing bounded image
  caches and normal two-second refreshes. Themes share complete artwork/fonts.
- Retain one-decimal GHz formatting from rc7.

## 0.2.0rc7 — one decimal for GHz

- Show CPU frequency in GHz to one decimal place (4.2GHz), including Faces,
  glass themes and the sensor layout. MHz stays whole-number precision.

## 0.2.0rc6 — glass-inspired theme collection

- Three offline gallery Faces: Glass · Glacier, Glass · Midnight and Glass · Orchid,
  with original shaded glass cards, rounded shapes, pill details and Inter type.
- Themes retain media playback and work with the existing font/accent/unit/editor
  controls. Shared bundles include artwork, fonts and complete license notices.
- Checksum-verified package artwork, persistent accepted snapshots and release
  asset audits; simulated glass uses static cached images without live blur.

## 0.2.0rc5 — offline font picker

- Searchable, categorized Face and per-layer font picker with real Face previews,
  Apply/Cancel and twelve bundled open-source families, including license texts.
- Portable font defaults/styles under schema 5; accepted choices survive catalog
  updates and exports include actual font bytes and complete attribution.
- Editor undo/redo and CLI font listing/apply/export; bounded font caches and
  corrupt-resource failures retain the previous working panel selection.

## 0.2.0rc4 — text-only backgrounds

- Remove the full-overlay background UI, CLI flags and generated panel tint.
  Background color/opacity now apply only behind text; text remains opaque.
- Migrate earlier full-panel settings to text backings, preserving explicit
  existing text backing choices. Shared definitions/export omit retired fields.

## 0.2.0rc3 — overlay background styling

- Face background dialog with local previews, readout color/opacity, optional
  full-panel color/opacity, and explicit Apply/Cancel. Text remains opaque.
- Editor background styling with undo/redo and CLI apply/export flags; copies,
  shared bundles and active snapshots preserve styling under Face schema 4.
- Existing Face defaults preserve their pixel output. The UI documents binary
  panel-transparency limits; no USB protocol timing or format changes.

## 0.2.0rc2 — monitoring during physical transfers

- Read-only performance snapshots bypass the USB queue using the existing
  thread-safe recorder, so normal overlay transfers do not exhaust the soak
  recorder's five-second control timeout. Device work remains serialized.
- Found during native Wayland/ROM 89 installation validation; add a regression
  test that reads a report while a simulated upload still owns the USB queue.

## 0.2.0rc1 — community adoption preview

- Monotonic, byte/time-bounded firmware reply drains prevent noisy devices from
  holding the owner indefinitely; ordinary conservative windows remain.
- Read-only bounded `lumi soak` evidence recording and an explicit physical
  validation/protocol-investigation handoff.
- Portable attributed image/font Face bundles with bounded native decoding,
  checksum/path validation, staged mask-budget checks, and recovery behavior.
- Visual Face editing with snapping, groups, palettes, variables, validated
  save-copy/application, and bounded undo/redo.
- Opt-in curated community browser with pinned verified downloads, bounded
  offline caching, and a repository contribution workflow.
- Required CI protects master, and preview releases rerun checks on the exact
  tag before attaching audited wheel/source artifacts, provenance and checksums.
- Physical/native-desktop validation remains open in issue #10; this is a
  qualified preview, with conservative protocol timing.

The adoption changes below are included in this preview.

- Cropped static text/plate tiles use a bounded per-layout cache, preserving
  original alpha-compositing order. Preview layouts retain bounded render state.
- Legacy image widgets use a bounded, file-version-aware decoded cache and
  reject oversized input/target dimensions before decoding. Analog clocks now
  declare their clock-channel dependencies for filtered/shared sampling.

- Shared owner/preview snapshots replace normal duplicate GUI sensor polling.
  One background sampler schedules needed providers independently; preview demand
  expires when hidden. Slow backend reads do not block the serial operation queue.
- Digital clock/date layouts render at visible minute/midnight boundaries and
  catch wall-clock jumps or transfers crossing a boundary. The owner idle loop
  checks at most once per second; queued commands still wake it immediately.

- CLI/GUI video and positioned-media preparation use a content/recipe-keyed,
  hash-verified conversion cache bounded to 128 entries and 512 MiB of outputs.
  Consumer leases prevent eviction during upload; failures never publish partial
  conversions. Encoder runtime/output are monitored, and GIF conversion is finite.
- Known uploads can be reused within one owner connection; replacing/deleting
  destinations and reconnect/shutdown invalidate reuse records. `lumi cache`
  inspects or clears regenerable conversions while preserving saved media copies.

- Accepted upload inputs stay open across client disconnects and atomic source
  replacement. Regular-file/size checks run before queue acceptance; completion,
  queue rejection, and shutdown release descriptors. Saved state keeps the
  original source path.

- GUI/CLI Face duplication, styling reset, and default-face restoration;
  concurrent imports/copies use a library lock. Sample previews use a bounded
  64-entry/8 MiB content cache and return independent images.

- Vectorized mask run detection replaces the per-pixel Python loop while
  preserving alpha thresholds, flat scan order, capped-run behavior, and packet
  output. Controlled changing-Face CPU/time fell about 74%; mask encoding itself
  fell from 7.558 ms to 0.113 ms. Invalid wire dimensions/caps are refused, and
  a visible one-pixel mask no longer overruns its output allocation.

- Prepare each overlay's immutable color/mask pair once and reuse its mask for
  Face budget validation and transfer. Synthetic changing-Face processing used
  about 46% less CPU/time in a controlled comparison; physical reply windows and
  wire payloads are unchanged. Encoded payloads are released after each tick.

- Bounded performance counters/timings for owner operations, overlay rendering
  and encoding, sensor providers/subprocesses, USB helper writes, and reply drains.
- Read-only `lumi perf` reports service CPU/RSS/context switches and stage timings;
  `lumi benchmark` exercises Face rendering/encoding with synthetic sensors and
  no hardware I/O. Protocol timing and payloads are unchanged.

- Linux app-menu launcher with literal-path escaping, XDG data-directory support,
  activation recovery, rollback compatibility, and managed-entry uninstall cleanup.
- First-launch Setup page with background diagnostics, actionable remedies,
  refresh/copy-report controls, and persistent desktop preferences. Later launches
  return to Faces; Setup remains available. Initial connection no longer blocks
  the window with a progress dialog.

- Local Faces gallery with three built-in layouts, immediate sample previews,
  accent/MHz/GHz customization, and JSON import/export through GUI and CLI.
- Bounded declarative face validation, sensor-role fallbacks, active-definition
  snapshots, failed-application recovery, and latest-pending selection replacement.
- Hidden media/overlay previews pause; media listing/decoding and sensor discovery
  wait until their tabs are opened. Overlay polling uses only relevant providers.
  Physical transfer timing is unchanged; new Faces hardware validation is pending.

- Atomic, flushed saves and validated backups for overlay settings, playback,
  brightness, and upload history; corrupt originals remain available for recovery.
- Versioned overlay/playback documents, legacy format migration, extension-field
  preservation, and guards against overwriting newer schemas.
- Locked updates and GUI field patches prevent unrelated client changes being lost.
- Cleared playback/history cannot be resurrected from their backups. Settings
  I/O errors no longer trigger USB recovery, and repeated corrupt reads are rate limited.

- Staged installation into separate environments, dependency/import validation,
  atomic launcher selection, and automatic restoration after failed activation.
- `lumi rollback` and `./install.sh --rollback` restore the previous environment;
  interrupted activations retain a recovery journal.
- Legacy venvs stay in place as rollback targets. Installer/uninstaller locking
  and startup process identity checks protect version switches.
- The local socket accept backlog now matches the handler limit for client bursts.

- One persistent panel owner with a versioned local socket API and serialized
  device commands/overlay updates; GUI attach/detach does not reopen the panel.
- GUI and CLI use the service; it starts on demand and offers explicit status/stop.
- Bounded queues, progress streaming, duplicate-owner rejection, and reconnect backoff.
- Accepted transfers survive client disconnects; explicit shutdown finishes an
  active operation before power-off. New architecture hardware checks are pending.

- Configurable CPU/GPU sensor overlays, persisted styling, and sensor discovery.
- Fastest-core automatic CPU frequency and selectable MHz/GHz display.
- Bounded serial transfers, exclusive access, and scoped USB recovery.
- Read-only `lumi doctor` diagnostics, including JSON reports and desktop checks.
- Installation prerequisites checked before modifying the app installation.
- CLI propagates command return codes, including GUI startup failures.
- Automated package/desktop checks, contributor guidance, and a release checklist.

Known limitations: full overlay refreshes take roughly ten seconds on the tested
panel. The persistent-owner architecture still needs physical continuity/soak
validation. Other panel sizes and firmware remain experimental.
