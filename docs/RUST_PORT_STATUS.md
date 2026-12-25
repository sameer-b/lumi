# Rust port status

This is a progress ledger for [`RUST_PORT_PLAN.md`](RUST_PORT_PLAN.md). The
`port/full-rust` branch is an active rewrite and is not ready to replace the current Lumi
package. Native package candidates are qualified in isolated profiles only. The existing Python application remains the
only qualified application and the panel's only production owner.

## Rust workspace today

- Dec 24: `lumi benchmark-text-cache CASE OUTPUT.json` replaces the Python
  240-tick text-cache benchmark. All three workloads match independently captured
  Python full color/mask sequence hashes and send counts (5 static, 240 each
  changing). Qualification caught two harness parity details before merge:
  constructor sample priming and system-default font selection for Telemetry.
  Portable tests pin the existing licensed DejaVuSans fixture and record source,
  tool and font hashes. Runtime benchmarks preserve normal system-font fallback
  and report its hash. Native cache statistics expose occupancy, byte/entry limits,
  hits/misses and evictions without changing pixels or the refresh policy.
  All 74 affected app/renderer tests pass, both focused benchmark regressions
  pass on Rust 1.88, strict workspace Clippy/headless checks pass, and 34 default
  renders plus 8,160 pixel/wire variants remain exact after cache instrumentation.
  Native stage timings cover a full tick/synthetic sink and are not directly
  interchangeable with the narrower Python render stage. Reports preserve
  existing outputs and require no panel, live sensors or external commands.
  This provides measurement tooling, not a daemon/hardware performance claim.

- Dec 24: deterministic Face capture is now native through
  `lumi capture-face-frames OUTPUT.json`; the obsolete Python capture script is
  removed. The optimized executable generates the same 8,160 key/hash pairs as
  the independent Python fixture, including RGBA pixels, combined color/mask
  bytes, all bundled fonts, frequency/time units and missing sensors. It runs
  with an empty PATH/profile, leaves that profile untouched, and never opens
  hardware. Completed output is mode 0600; existing files and dangling links
  remain unchanged. Two focused regressions cover reference clock/sensor/wire
  cases and output protection. Evidence is in the external native-release
  qualification directory's `frame-capture-audit.json`. This does not remove
  the remaining USB/kernel capture, plotting, theme-authoring or measurement
  tool gates and makes no physical-rendering claim.

- Dec 24: the tag release workflow and archive assembler now use Rust instead
  of Python. `lumi artifact-info` reports the embedded resource inventory without
  creating a profile, contacting hardware or requiring commands on PATH. Native
  assembly checks the exact clean source commit, numbered preview/Cargo version,
  optimized desktop/community features, ELF architecture, actual dependency graph,
  complete notices and all 66 embedded resources. It exports raw Git blobs,
  retaining export-ignore/export-subst files unchanged and rejecting links and
  tracked Python artifacts. Existing output is never overwritten. The build-time
  commit stamp is a declaration; this is not reproducible-binary attestation.
  The 19 build-tool checks include a complete
  synthetic packaging fixture; that stub proves packaging behavior only.
  Full workspace qualification passes 456 tests before the final additional
  community-inventory check; targeted final tools/community tests pass, strict
  workspace Clippy and headless checks pass, Rust 1.88 targeted tests pass, and
  the 34 default renders plus 8,160 pixel/wire comparisons remain exact.
  A separate, private pure-source qualification checkout (not a publication or
  full-port candidate) builds the real optimized application with its own commit
  stamp. Both assembled archive checksums verify. Independent archive inspection
  matches all 1,444 tracked source files byte for byte, confirms 66 resources,
  12 font notices and 338 dependency notices plus manifest. The extracted binary
  passes all four private-uninstall process cases and actual isolated
  install/upgrade/selection-rollback/uninstall while preserving personal data.
  System operations remain stubbed; the production owner stays PID 1124.
  Evidence: `lumi-qualification-20261224/native-release` outside the checkout.
  The main development tree still deliberately fails Python-removal/source and
  final-version gates; remaining maintenance tools, full parity, hosted CI,
  protected-check migration and native physical qualification remain open.

- Native uninstallation was audited and merged into the port in PR #63, merge
  `438c18f`. Alpha 12 pins that source and passes 448 tests in the updated
  official core/extra Arch clean chroot, the catalog check, 34 exact default
  renders and 8,160 exact pixel/wire variants. The extracted package passes
  empty-PATH CLI/doctor checks and all four private-uninstall process cases.
  An explicit release-artifact test now performs offline install, a second
  install, actual selection rollback and uninstall while preserving personal
  settings/media, with system operations stubbed. The separate staging test
  verifies new/prior executable integrity; it alone does not prove rollback.
  Inside the disposable chroot, pacman-installed native Lumi refuses private
  purge/uninstall before creating a private installation directory; all 373
  package files remain present. Existing personal-data markers and the package
  executable checksum also remain unchanged. Payload inspection finds no Python artifacts,
  C codec dependencies or RPATH/RUNPATH; notices remain 338 plus manifest.
  Pinned-SPDX namcap has no E records. Host stable Lumi remains rc20; no native
  candidate is activated on the real panel. These checks leave native physical,
  real privileged cleanup, full-port and official repository gates open.

- Dec 24: native private uninstallation now implements `lumi uninstall` and
  `./uninstall.sh`. Settings, Faces and media survive ordinary removal;
  `--purge` deletes personal data. Two empty installation lock files remain so
  concurrent and later installs cannot acquire replacement lock inodes during
  removal. Source-installed 99-lumi udev cleanup and optional linger removal
  preserve the previous functionality; `--keep-udev`, `--keep-linger` and
  `--disable-linger` provide explicit choices. Interactive terminals retain the
  linger question; noninteractive invocations preserve it unless explicitly
  disabled. Package-managed copies refuse private removal.
  Both unit and manual owners require process identity before shutdown;
  service-manager errors, foreign units/owners, unsafe links and lock conflicts
  abort removal. Privilege/stop/setup failures retain app and personal files.
  A real private daemon on an explicitly nonexistent device path caught a
  shutdown/probe reset race; read-only exit confirmation handles that reset
  without replaying shutdown. Source wrappers can use an adjacent release
  executable, Cargo or an installed native uninstaller after Cargo is removed,
  and never select a legacy Python launcher automatically.
  Five setup regressions, four process-level CLI cases, native rule/unit
  identification, helper exit-status and two bootstrap checks supplement the
  existing tests. A full workspace checkpoint passes 448 tests; OS calls are
  isolated stubs and no real panel or privileged host cleanup is exercised.
  All 86 affected tests also pass on Rust 1.88, strict workspace Clippy and
  headless checks pass, and ten repeat manual-owner shutdown tests pass. The
  service-state check also verifies MainPID while a unit is activating or
  deactivating, so an is-active exit code alone cannot authorize deletion.
  Read-only production telemetry retains PID 1124 in ready state, with eight
  additional overlay frames and zero new send failures during qualification;
  visible pixels are not established by these observations.
  Native release workflow migration and Python removal remain open.

- Exact clean export `667ea19` passes all 435 workspace tests locked/offline.
  A subsequent installer audit found and fixes a stale-pointer ownership gap:
  a private `current` link alone cannot authorize stopping a service from a
  different installation. Native PID/executable (or legacy command-line)
  identity is now checked against the managed target before staging/system
  preparation and again at activation. A regression verifies that an unrelated
  owner stays running, existing pointers/desktop stay intact, and no candidate
  or activation journal is created. Targeted app/setup regressions, strict
  Clippy and Rust 1.88 checks pass. Host installation/service state is unchanged.
  The same identity requirement also protects interrupted-activation recovery:
  a saved journal cannot authorize stopping a foreign service. Recovery accepts
  a verified managed selected/saved target, refuses a manual owner, and leaves
  the journal, pointers and desktop entry intact when ownership is unproven.
  Existing failed-activation/restoration regressions continue to pass.
  A real CLI check against the existing service's read-only PID identity also
  rejects a private stale-pointer fixture before staging; the production PID,
  fixture selection and desktop remain unchanged. Its empty candidate cannot
  pass staging even if the guard fails, so this check cannot reach system
  preparation. Latest full workspace run at the initial guard checkpoint:
  436 tests, strict Clippy and headless checks pass.

- Native `lumi usb-report INPUT [--output OUTPUT]` replaces offline USB ACK
  analysis. It streams filtered captures (65 MiB total, 128 KiB per record,
  300,002 records maximum), preserves incomplete-cycle/drop accounting and
  retains the HCD/prefix-only limitations. It opens no USB endpoint. Thirteen
  full expected reports match the stable Python oracle at `57257e6`, source
  `tools/analyze_usb_acks.py` SHA-256
  `68a0f2ef0be8027c802855cbe8410566c073f12ff88e53be0277b6e85b1fe672`.
  Fixtures are committed in `rust/app/fixtures/usb-reference.json`; additional
  tests cover ACK trimming, malformed prefixes, truncated files and symlinks.
  Latest completed full workspace run before this addition: 431 tests, strict
  native static-check command and headless checks pass. USB-report targeted
  regression and Clippy checks pass; the production owner is unchanged.
  All 13 cases also match through the headless release CLI. On a synthetic
  100,000-completion / 10,500,117-byte capture, three local runs had median
  elapsed times of about 49 ms native versus 136 ms Python. Live `/proc` VmHWM
  samples peaked at 7,092 versus 12,920 KiB. Sampling at about 1 ms does not
  guarantee the final peak; this one parser workload establishes no daemon,
  desktop, power or hardware performance result. Raw timings, binary hash and
  complete output comparison are retained in private qualification evidence.

- Native `lumi soak-report INPUT [--output OUTPUT]` replaces the read-only
  Python soak summarizer. It bounds input to 64 MiB / 10,000 JSONL records,
  treats a truncated final record as incomplete, rejects malformed complete
  records and avoids comparing counters across owner lifetimes. Twelve complete
  synthetic reports match the independent stable Python oracle except for the
  current check timestamp. Committed expected data is in
  `rust/app/fixtures/soak-reference.json`, captured from
  `tools/summarize_soak.py` at `57257e6` (source SHA-256
  `47d74fa48f6ed5ea8f8f99fa13e4a1be954439979b67bd5feb92b106c4381405`).
  Tests cover partial files, malformed records, failures and process changes;
  targeted strict Clippy and Rust 1.88 checks pass. Reports explicitly retain
  the physical-validation limitation.

- Alpha 11 pins `a59e90e`: 428 clean-chroot tests, the native catalog check,
  34 exact default renders and 8,160 exact variants pass. The extracted package
  passes empty-PATH CLI and offline staging/rollback checks. No Python artifacts,
  C codec linkage or ELF RPATH/RUNPATH were found; 338 notices plus manifest
  remain. Pinned-SPDX namcap reports no E records. The later soak-report change
  is separately qualified. Read-only production telemetry retained the same
  owner PID and recorded ten successful overlay frames with zero new send
  failures during this work; this does not establish physical visual output.

- Native maintenance now includes offline community catalog generation and
  checking (`lumi-build catalog [--check]`), with filename/Face identity checks,
  bundle/asset validation, normal/extreme render-budget checks and atomic index
  replacement. The shipped catalog regenerates byte for byte, and a bad bundle
  leaves the previous index intact. Rust CI now invokes this check. The native
  `lumi-build check` command runs formatting and strict workspace Clippy without
  a shell or Python; tests confirm it stops on the first failure. The older
  Python generators remain reference sources pending release/source cleanup.
  Exact committed export `fd8b383` passes all 424 workspace tests locked/offline;
  subsequent maintenance additions have targeted regression checks.

- Release-tool migration has started: `cargo run -p lumi-build-tools --
  source-audit --root .` now rejects Python source, bytecode, wheels,
  extensionless Python launchers and source symlinks. It excludes Git internals
  and build output directories and limits traversal to 250,000 entries. Tests
  cover interpreter launchers, bytecode, build exclusions and symlink escapes;
  strict Clippy and Rust 1.88 checks pass. The current mixed source tree
  intentionally fails this gate; Python removal and native release/bootstrap
  replacements remain unfinished. A separate reference checkout preserves the
  Python implementation for subsequent behavior comparisons.
  `lumi-build preview-manifest` also replaces preview artifact hashing and
  provenance generation in Rust: numbered SemVer previews, exact commit,
  HTTPS checks URL, bounded regular artifacts, unique safe names and a new
  evidence directory are required. This records pending physical qualification;
  it does not certify archive contents or enable stable publication. Workflow
  integration and replacement of the old wheel/source audit remain pending.
  The source `install.sh` now delegates to the native Rust installer, using
  Cargo or an explicit absolute `LUMI_NATIVE_RELEASE` executable. It preserves
  daemon/no-daemon/rollback choices. Stub-executable tests check argument
  forwarding and paths with spaces without touching a service or installation;
  all nine initial build-tool tests pass on stable and Rust 1.88, and a tenth
  test rejects invalid provenance and symlink artifacts before evidence writes.
  The old uninstaller
  and release workflows still require migration. This development bootstrap
  does not make the rewrite qualified for production replacement.

- Native MPEG-4 Part 2 covers qualified AVI, MOV/MP4 and Matroska paths,
  including Xvid quarter-pixel prediction at visible boundaries. Eighty-eight
  container inputs pass 440 complete independent comparisons: 21 AVI / 105,
  46 MOV/MP4 / 230 and 21 Matroska / 105. Twenty-four native preview/cache/
  encode/decode combinations and inspected isolated desktop captures pass.
  The decoder foundation now covers 16 elementary sources / 378 frames; all
  1,292 upstream unit tests pass. Full workspace: 419 tests; strict Clippy,
  Rust 1.88 and headless checks pass. Notices remain 338 files with updated
  compatibility attribution. Missing Matroska duration inference, broader
  media/desktop/performance parity and native physical qualification remain
  gates. The stable production owner is unchanged.

- Earlier JPEG movie checkpoint: 403 passing workspace tests, strict Clippy,
  Rust 1.88, headless checks and a clean locked/offline Git export. Alpha 8
  builds successfully in the Arch clean chroot; 34 default renders and 8,160
  pixel/wire comparisons remain exact. Extracted CLI and offline staging pass.
  See RUST_PACKAGE_QUALIFICATION.md; the stable host application is unchanged.

- Native MPEG-4 Part 2 decoder foundation now passes 12 independent complete
  pixel/timestamp comparisons (286 frames), including I/P/B, packed Xvid,
  H.263/MPEG quantization and cropped FFmpeg qpel/four-vector streams. The
  bounded adapter became a workspace crate before the AVI integration above.
  Its documented vendored compatibility patch preserves upstream transforms
  and adds the reference's simple integer IDCT. All 1,292 upstream unit tests
  pass; the workspace passes 408 tests, strict Clippy and Rust 1.88 checks.
  Xvid qpel was rejected at that checkpoint; the later origin-bound fix
  above resolves the measured mismatch without an approximate fallback. Audit retains zero known vulnerabilities/six warnings.

- AV1 main-profile ten-bit preparation now uses the same precision-preserving
  path as HEVC Main10. Twenty-one IVF/WebM/Matroska/MP4 inputs pass 126 complete
  independent comparisons, including hidden/show-existing frames, film grain,
  VFR, lossless gradients and a true display matrix. Native preview/cache
  preparation and an isolated idle-window capture pass. At that checkpoint: 377
  tests; strict Clippy, Rust 1.88 and headless checks pass. The dependency
  versions are unchanged and notice collection remains 334 files.

- Current hardware observation has changed: after a later host reboot, the
  installed stable rc20 owner reports ready for ROM 89 / 480×480 and continues
  sending overlay frames with some color replies. The native client reads the
  same ready state without starting an owner. Visible output remains unverified.
  The private eight-hour read-only observation completed: 481 ready samples,
  zero monitoring errors over 28,800.006 seconds. This observes the stable
  Python owner and does not prove visible output or native playback. Earlier
  freeze/connecting-only statements below are historical observations.

- Native HEVC Main10 now preserves ten-bit planes through scheduling,
  container rotation, resizing, preview conversion and positioned composition.
  Ninety independent complete comparisons cover fifteen sources, including
  cropped CTBs, B/VFR, edit trimming, hvc1/hev1, Matroska, odd projected sizes
  and verified display matrices. Native preview/cache preparation and an
  isolated real-window preview pass. Full workspace: 373 tests; strict Clippy,
  Rust 1.88 and the headless build pass. HDR/exact RGB color, other profiles,
  other profiles/metadata, packaging and physical playback remain gates.

- Native AV1 main-profile 8-bit 4:2:0 decoding now passes 100 independent
  complete comparisons across IVF/WebM/Matroska/MP4, including hidden and
  show-existing frames, film grain, lossless/VFR, CFR/preview, scale and position.
  Native preview/cache preparation and an isolated real-window preview pass.
  The AV1 integration checkpoint passed 367 tests, strict Clippy, Rust 1.88 and the
  headless build. Current audit: zero known vulnerabilities, six unmaintained
  warnings (the AV1 graph adds paste). Native notices collect 334 files.
  Other profiles/metadata, packaging and physical playback remain gates.

- Native transcode scaling now uses the qualified fixed-point video sampler.
  All 192 complete resized/rotated AVC, HEVC, VP8 and VP9 captures match
  independent FFmpeg output exactly. Luma and codec-default chroma phases are
  separate. Cache revision 6 invalidates older converted outputs. Cascaded
  filters retain the previous fallback; custom chroma metadata, high bit depth,
  physical playback and broader metadata remain gates.

- Native bounded HEVC Main-profile MP4/Matroska now passes 36 independent
  pixel/timing/CFR/position/preview comparisons, including B frames, edit-list
  trimming, VFR and both hvc1/hev1 entries. Configuration/length/error guards,
  native preview/preparation and an isolated real-window capture pass. Main10,
  other formats/metadata and physical playback remain separate gates.

- Native VP9 profile-zero input now decodes through IVF, WebM and Matroska.
  72 independent pixel/timing/CFR/position/preview comparisons cover 18 inputs,
  including indexed hidden references, show-existing packets and variable-rate
  timing. Packet headers are checked before decoder allocation; native preview
  and leased H.264 preparation pass, along with an isolated real-window capture.
  Higher profiles, MP4 VP9, other codecs/metadata and hardware remain gates.

- VP8 WebM/Matroska now uses the same bounded decoder as IVF. Fifty-two new
  decoded/CFR/positioned/preview captures are exact, including hidden reference
  frames, omitted durations, discarded audio and both document types. Combined
  VP8 coverage is 72 independent comparisons. A bounded rate probe reproduces
  the reference's missing-duration fallback; container-hidden frames still
  update references. Existing AVC and GIF fixtures remain unchanged. Other
  containers, odd VP8 sizes, lacing, color/scaling and physical playback gates
  remain open.

- Native VP8 IVF input now previews and converts through the shared client
  pipeline. Twenty independent decode/CFR/positioned/preview comparisons are
  byte-exact, plus a hidden-alt-ref case with exact pixels/timestamps. The
  decoder has input, metadata, packet, pixel and time bounds, catches malformed
  decoder panics, and never replays failed packets. Shared lazy CFR scheduling
  fixes prior-frame duplication and EOF holds without changing existing AVC
  or GIF references. Cache revision 3 prevents reuse of older timing results.
  VP8 WebM/Matroska, odd/scaled sources and broader codec coverage remain open.

- Plain GIF conversion now preserves the reference decoder's transparent RGB
  before dropping alpha, distinct from positioned black-canvas composition.
  Eight plain-upload captures have exact frame selection/luma and a one-value
  chroma bound, while Qt preview captures remain unchanged. Both GIF paths use
  the bounded chroma filter. The native conversion-cache revision advanced to
  avoid reusing intact older outputs; a seeded old-cache migration test passes.

- Odd/tiny GIF sources now use explicit decoded source planes with ceil-sized
  chroma, independently of even encoder frames. Twenty-two new 1x1 through
  31x29 captures bring positioned GIF coverage to 52 cases with exact frame
  selection/luma and a one-value chroma bound. An odd 3x3 source also completes
  native encode/decode into three valid rotated 32x32 panel frames. Arbitrary
  scaling and exact fixed-point color parity remain open.

- Positioned GIF upload now filters chroma vertically with the reference
  bicubic kernel and composites using mean alpha, retaining only supporting
  source rows. This reduces the thirty disposal/transparency captures' maximum
  chroma discrepancy from 8/14/30 values to one, while preserving exact luma
  and frame selection. Residual scaler rounding, scaled transparent input and
  odd source sizes still prevent declaring exact upload parity.

- A shared bounded streaming GIF compositor now serves previews and both
  upload paths, with explicit Qt/FFmpeg initial-background policies. Thirty
  FFmpeg positioned captures have exact frame selection and luma, fixing an
  opaque restore-previous background error. Small even source frames no longer
  inherit the final H.264 encoder's minimum dimensions. Odd source dimensions
  and chroma filtering/transparent-edge color remain open; per-case regression
  bounds explicitly track chroma discrepancies rather than declaring parity.

- Rounded fills now match 2,096 captured Pillow masks, including joined
  corners, thin shapes and clamped radii. Thirty plate captures also qualify
  inclusive bounds and clipping. Scanline iteration preserves all reference
  reports while avoiding repeated corner predicates. Large legacy geometry
  retains a bounded fallback. Mean Face channel error is now 1.06010/255;
  outlines, text and full mask parity remain open. Five alternating release
  benchmark runs show effectively unchanged time and overlapping peak memory
  in the synthetic catalog workload; see `ROUNDED-REFERENCE.md` for limits.

- Source-over compositing now retains straight RGBA colors and matches 4,582
  independent Pillow pixel-pair captures, including transparent/opaque boundary
  cases. This fixes irreversible eight-bit premultiplication loss. Across all
  34 reference Face frames mean error fell from 1.15982 to 1.13156/255; eight
  cases have small increases because other widget/text differences remain.
  The whole-renderer gate still fails. Rust catalog hashes were deliberately
  updated only after this independently checked component correction.

- A Rust-only `compare_reference` example now verifies 34 committed stable
  Python RGBA/mask captures, checks Face/font/input hashes and full catalog
  coverage, and emits actual/difference images plus integer error totals. It
  fails on any pixel or mask difference. Initial exact parity still fails:
  only 2 masks match and mean channel error is 1.15982/255. This makes the
  renderer exit gate reproducible without a Python runtime; it does not waive
  the remaining rasterization and compositing work.

- GIF previews now composite native palette frames with Qt-compatible initial
  backgrounds and Keep/Background/Previous disposal. Thirty independent Qt
  RGBA captures cover opaque/transparent palettes, cropped rectangles, colored
  backgrounds and partial first frames. These exposed and fixed an opaque
  restore-previous case that the generic image animation iterator rendered
  transparent. Source/patch allocation, retained thumbnails, frame count and
  elapsed decoding remain bounded. This qualifies those preview cases; upload
  conversion disposal/color behavior and physical playback remain separate gates.

- Dependency review upgraded ZIP to 9.0.5 with only Rust DEFLATE support and
  the portal chooser to rfd 0.17.2 (0.18 requires Rust 1.92, above our 1.88
  minimum). ZIP filenames now propagate decoding errors explicitly. The
  2026-12-05 cargo-audit run reports zero known vulnerabilities. Six
  unmaintained warnings remain: chrono, paste, ttf-parser, zbus_names, zvariant
  and zvariant_derive. The latter three remain reachable through desktop
  accessibility even though the chooser no longer uses that stack; disabling
  accessibility to hide warnings is not an acceptable fix. These warnings are
  maintenance risks, not evidence that current functionality is vulnerable.
  The upgraded chooser passed four real private-bus portal requests, including
  Unicode paths, without opening a production dialog or panel connection.
  Its backend loads the system D-Bus library; the native Arch recipe explicitly
  declares D-Bus, the portal and backend guidance.

- Face import/export and image/video selection now use a native portal picker
  in a background worker, retaining manual path entry. One chooser can be active
  at a time; cancellation, stale/closed dialogs and edited media fields do not
  apply a result to another draft. Selection alone does not import, overwrite,
  upload or apply. The real Rust picker completed OpenFace, SaveFace, Image and
  Video requests against an isolated private portal service, including spaces
  and Unicode URI round trips, with no graphical dialogs or panel access.
  The native window also rendered the Matroska media preview and Browse control.

- Native AVC input now accepts bounded Matroska containers as well as MP4/MOV.
  The index retains packet offsets in the pinned source and reuses the existing
  AVC decoder/reorder/memory gates. Tests cover B-frame pixels, five CFR/VFR
  conversion sequences, positioned EOF behavior, unknown-size masters, block
  groups and track metadata after media data. Every truncated prefix of a
  synthetic document and deterministic header mutations fail without panics;
  oversized files are rejected before payload reads. Encoded/encrypted tracks,
  lacing, invisible blocks, codec delays, multiple enabled video tracks and
  nonstandard time scales remain explicit qualification gaps.

- Native AVC previews now animate the reference UI's bounded 10-fps/72-frame
  loop. Frames are thumbnailed to a 520-pixel maximum edge, and duplicate CFR
  frames share allocations. A 10-fps independent RGBA reference matches within
  the already documented three-value color-rounding bound. Superseded/closed
  workers cancel source decoding between frames. Rendering advances only on
  visible media draws and stays idle while hidden/minimized; Apply remains
  available during animation when the shown geometry is current.
  GIF previews preserve composited frames, per-frame holds, absent/finite/infinite
  repeat metadata, and final-frame completion. Isolated Qt observations establish
  sub-20ms→100ms preview holds and repeat-one→two-pass behavior. The GIF cache is
  bounded to 96 MiB/4096 thumbnails and rejects overflow explicitly rather than
  silently truncating. Real isolated movie and GIF window captures passed with
  owner startup disabled. Broader codec/color/disposal qualification remains.
- Native serial message writes preserve the reference's absolute three-second
  write budget even across positive short writes/EINTR, restore read timeouts,
  and route generic flush through bounded output-queue polling. Tests exercise
  a steadily progressing but over-deadline device, zero writes and disconnects.
  This has not been installed over the production Python application and does
  not establish recovery of the currently unresponsive physical panel; see
  `MAINTAINER_ISSUES.md` for the failed remote-recovery evidence.

- Positioned AVC/GIF preparation now follows the legacy 24-Hz black-canvas
  composition path, including final-presentation-timestamp EOF, chroma-aligned
  negative offsets, crop and mounting rotation. Eleven synthetic reference
  clips were independently recaptured with FFmpeg and match committed bytes.
  Native unscaled output matches exactly; scaled planes currently allow up to
  three channel values of drift and GIF color conversion up to two, which remain
  exact-parity gates. Cache leases and source fingerprints protect preparation
  through upload, and malformed/stale inputs never trigger upload. The desktop
  can load a video/GIF first-frame preview, pan/zoom it and explicitly apply it;
  media types are kept distinct to prevent applying a stale image as a video.
  A real isolated native-window video capture passed with owner startup disabled.
  Broader color/codec/disposal qualification remains open.

- Media image framing is connected end to end: a typed/coalesced worker retains
  one decoded source; the canvas supports pan, cursor-centered zoom, fit/center,
  and mounting rotation on apply. Live overlays remain fixed in panel space.
  Preview fingerprints bind apply to the loaded source; changed files are
  rejected before upload, even when an old converted output is cached. The
  leased client preparation runs outside the service executor. Scrollable media
  controls remain reachable in small windows. Headless pointer tests exercise
  real drag/wheel events and verify the exported geometry; a real native window
  capture also rendered the positioned image and live-overlay preview without
  starting or touching the panel. Broader animated-preview qualification remains open.

- Positioned-image primitives now match 48 captured full-RGBA reference cases,
  41 independent bicubic resize/crop cases, and 69 circle-mask hashes. Geometry
  retains stable integer truncation, paste/alpha behavior, circle clipping, and
  mounting rotation. The sampler computes visible output only with bounded row
  caching, including huge zooms without conceptual-image allocation. Transparent
  interpolated RGB and the one-pixel circle edge case are covered explicitly.
  Pillow/PIL attribution is retained; no Python/Pillow runtime is used. Client
  and interactive positioned-media integration is the next gate.

- `PKGBUILD.rust` now builds a separate native Arch qualification candidate from
  pinned/hashed source with no interpreter, Qt, or FFmpeg runtime dependency.
  An isolated makepkg build passed all 264 tests and desktop/diagnostic checks;
  its 9-MB compressed payload contains no Python code/environment. Extracted
  help/fonts/catalog/doctor work with an empty helper PATH outside the checkout.
  The package preserves font and component notices. Stale local SPDX checker
  data was distinguished from valid license metadata without modifying the host.
  See `RUST_PACKAGE_QUALIFICATION.md`; no package was installed or published.

- Real native desktop qualification now captures only the isolated application's
  framebuffer and closes automatically. Wayland renders successfully on the
  tested GNOME/NVIDIA desktop. A forced X11 `GLXBadFBConfig` was found and corrected
  with a one-time fresh-process software-rendering fallback for graphics errors.
  The Wayland, explicit software-X11, and automatic-X11 captures are byte-identical.
  The example never starts a panel owner; capture is excluded from normal builds.
  See `RUST_DESKTOP_QUALIFICATION.md` for the sample and limits. This is not
  full interactive/visual parity or physical panel qualification.

- `lumi-build-tools`: a native release notice collector consumes locked Cargo
  metadata plus the actual target/feature dependency tree, excluding unused
  optional/dev dependencies. It preserves software and embedded GUI-font notices,
  refuses missing/unsafe/ambiguous sources, and emits an attribution manifest.
  Workspace-level notices omitted from crate archives are pinned to upstream VCS
  commits and checksums, verified against each crate identity during offline
  collection. The default desktop graph produced 295 component notice files.
  Three focused tests, strict Clippy, and Rust 1.88 checks pass; a clean-source
  package build remains the next packaging gate.

- Native private installation now stages and verifies ELF release executables,
  records checksums, registers the desktop, and journals current/previous/launcher
  pointers before activation. Candidate preparation leaves the activation lock
  available; concurrent installations fail before staging. Failed start, health,
  enablement, and preparation tests restore the prior links/desktop/unit/owner;
  failed recovery keeps the journal and both versions for explicit retry.
  The OS integration supports bounded systemd/sudo helpers, package ownership
  guards, display handoff, native PID/executable/version health, and legacy
  recovery metadata inspection without evaluating Python in the installer.
  Native health uses `/proc/PID/exe`, including a stable launcher in argv.
  CLI `install` defaults to no new service setup; `--daemon` explicitly enables
  it, while `--no-daemon` and `--rollback` retain familiar spellings. Existing
  running managed services still restart after successful staging.
  A 30-MiB optimized binary was staged/verified in isolation with an empty
  helper PATH and rejected after tampering. This is not a production activation:
  no systemd unit, USB rule, production launcher, or panel owner was changed.

- Native `cleanup` now previews/removes inactive private versions while preserving
  current/rollback/launcher targets, running code, extra retained versions,
  unrecognized files, and modified native binaries. It recognizes legacy managed
  environments without executing an interpreter. Process checks cover argv,
  working directory, selected environment paths and mapped code, with bounds and
  fail-closed inspection. Apply rechecks references before/after quarantine and
  restores candidates on uncertainty. Pending activation journals, unsafe pointers,
  symlinked versions, and unmanaged launchers prevent cleanup. All cleanup tests
  use temporary installations and injected/fake process trees.

- `lumi-setup`: native personal setup backup/restore with the stable schema-1
  manifest, private `.tar.gz` plus SHA-256 sidecar, settings/Face assets/selected
  local video, and relocation to the new account. Restore accepts both archives
  and old extracted bundles, verifies every path/size/hash before config writes,
  rejects links/special files and active owner sockets, and preserves conflicting
  settings before replacement. It shares the activation lock with startup and
  rejects settings changed while waiting for that lock. `--check` writes nothing.
  A process test round-trips the native CLI with no helper programs in PATH.
  Archive hashing streams through a bounded buffer; payload/file/directory counts
  and decompressed entries are bounded. Newly created archives contain no Python
  restoration script. This does not yet qualify the full installer/migration.

- CLI parity now includes overlay listing/configuration/backgrounds, local
  metric inspection, synthetic renderer benchmarks, and finite read-only soak
  recording. The recorder exclusively creates private, bounded JSONL evidence,
  stops after the first owner failure, and never starts a service. Static and
  changing benchmarks exercise the actual renderer/frame-refresh policy with
  the same synthetic readings as the reference. Shared samples preserve gallery
  preview pixels and worst-case Face preflight.
- Native CLI video/GIF and desktop video upload now prepare GIF or AVC MP4 in
  the client worker, retaining the conversion-cache lease through upload. Panel
  overlays remain owned by the service during preparation. Raw panel-ready MP4,
  rotation, filenames, and upload-without-play are supported. Tests verify native
  MP4 outputs, cache reuse, exactly-once rotation, and no upload after conversion
  failure. This is development integration, not physical codec qualification;
  other source codecs/containers and positioned video remain open.
  At this checkpoint, 238 workspace tests pass with all features, together with
  strict all-target Clippy and Rust 1.88 compatibility checks.

- Native service bootstrap now attaches to healthy API-v1 owners, serializes
  startup under installer/launch locks, and starts the explicit native executable
  in a detached session. Systemd is used only when its executable matches;
  an installed Python unit is never selected by a source Rust build. Incompatible
  or unhealthy endpoints fail closed without spawning a competing owner.
  CLI controls and desktop reconnect use this path; status/performance/doctor
  remain read-only. Stop waits for socket removal. Health replies have a total
  deadline, including a full socket backlog or trickled records. Existing
  insecure runtime directories are rejected without changing permissions.
  Process tests use temporary homes and a deliberately nonexistent serial port.
  The complete workspace passes 232 tests with all features, strict Clippy,
  and Rust 1.88 all-target/all-feature checks at this checkpoint. Progress from
  file operations also survives unrelated owner-status completions.

- `lumi-diagnostics`: native read-only setup/CLI reports, package-aware USB
  guidance, supported-port metadata and ACL-aware permission checks, and owner
  health through the ping endpoint. The native `doctor` CLI supports JSON,
  desktop, system-only, and no-device modes without Python/FFmpeg prerequisites.
  Reports never open/wake/reset a panel or start a service. The Setup screen
  runs checks in a worker, copies reports, offers explicit reconnect/navigation,
  and preserves first-run preferences when Faces are visited.

- `lumi-community`: explicit refresh pinned to a repository commit, strict
  catalog metadata/path validation, hash-verified bundles and offline cache,
  bounded pruning, preview preflight without installation, and explicit import.
  Fake-fetch tests cover the shipped community bundles and malformed/tampered
  inputs. Default desktop builds include native HTTPS using Rustls's Ring
  provider. Loopback certificate/hostname/body/deadline checks and an isolated
  GitHub refresh passed. Third-party crypto internals follow the dependency
  scope in the accepted plan; see `RUST_TLS_QUALIFICATION.md`.
  The native browser now previews verified Faces without installation, offers
  explicit import/import-and-apply, and retains bundled public examples offline.
  Community previews use a separate bounded worker so downloads do not block
  the editor preview. Downloads require an explicit refresh; startup and
  browsing the bundled catalog do not contact the network.

- `lumi-face-core`: Face schema validation for the current formats, option
  normalization, group/design expansion, editor state and undo, font catalog,
  Face library operations, asset persistence, and bounded `.lumiface` import / export.
  Duplicate/export operations can now bake selected options into portable
  defaults, including embedded licensed fonts, with a bundle round-trip test.
  The native application's default catalog and packaged artwork are embedded;
  startup no longer requires a checkout or a Python resource installation.
  A catalog/asset test checks embedded resources against the shipped files.
- `lumi-renderer`: render-plan compilation and pure Rust text, plate, bar, and
  image rendering, with bounded font and decoded-image caches. A frame-refresh
  policy skips unchanged frames, reestablishes every 60 ticks, retains the last
  frame when a changed Face exceeds 350 mask records, and retries failed sends.
  Clock-only scheduling sleeps until the next minute/day boundary, detects
  wall-clock jumps, and retains the rendered sensor-text bucket. Sensor snapshots
  can now be converted directly into render metrics.
  A live Face controller now combines shared sensor activation/snapshots,
  cached rendering, mask budgets, frame comparison, and clock scheduling. It
  preserves the last good frame after render failure and retries transport
  failures; integration tests send into a fake sink rather than the panel.
  Legacy built-in/user JSON layouts, sensor readouts, gradients/vertical bars,
  analog clocks, arcs, history graphs, and bounded local images are connected.
  Sensor geometry/styling and brand gradients match captured reference fixtures.
  The embedded-font SHA-256 fixture now protects all 17 packaged Faces against
  the independent stable renderer captures. Exact 34-frame and 8,160-variant
  pixel/panel-payload gates also pass after native font integration.
- `lumi-protocol`: serial command packet, 249-byte bulk packet, BGRA, RGB565,
  brightness, and overlay alpha-mask encoders.
- `lumi-media`: bounded native H.264/MP4 encoding prototype, independent
  FFmpeg decode comparison for a generated clip, and Rust image preparation
  for JPEG uploads/full-panel bitmaps. A leased, hash-verified conversion cache
  now has atomic publication, changed-source rejection, bounded LRU eviction,
  and cross-process locking. Native GIF conversion streams decoded frames into
  the encoder; a variable-delay fixture matches reference frame selection.
  Native AVC MP4 inspection and incremental decoding now bound metadata,
  sample offsets, codec parameters, reference memory, and display reordering.
  High-profile B-frame and trimmed-edit fixtures decode byte-for-byte against
  independent FFmpeg captures. Streaming conversion applies container/user
  rotations and scales I420 planes without a lossy RGB round trip; 5/24/30/60
  fps and variable-rate fixtures match reference CFR output before encoding.
  The new `qualify_video` example performs offline conversion only. Other
  codecs/containers, scaling parity, color metadata, positioning, and physical
  playback still need qualification before connecting source-video uploads.
  See `RUST_CODEC_QUALIFICATION.md` for
  evidence and remaining input/resampling/panel gates.
- `lumi-platform`: safe Rust interfaces for Linux USB reset, monotonic time,
  process resource usage, and filesystem block counters. Documented FFI calls are isolated in this leaf
  crate; the rest of the workspace retains its unsafe-code ban. Non-USB reset
  rejection is tested.
- `lumi-device`: Linux serial-port enumeration and awake/dormant panel ID
  detection, wake-up polling, exclusive 115200 baud RTS/CTS serial opening,
  HELLO/ROM identification, byte-matched screen, brightness, and portrait
  startup commands, plus stored media play/image/delete/list/capacity and
  streamed uploads with progress callbacks. It also transfers overlay color
  frames and visibility masks with bounded acknowledgment handling and sends
  full panel-sized BGRA bitmap frames. It classifies recoverable Linux I/O
  failures and safely resolves a serial port to its supported USB device node.
  Recovery uses the Python-compatible shared lock and monotonic cooldown,
  permits one reset/reopen attempt for recoverable startup failures, and never
  resets a busy port. Lock contention and cooldown behavior have fake tests.
  Transport, recovery lookup, media, overlay, and bitmap commands have tests;
  no physical panel is touched.
- `lumi-settings`: generic JSON persistence with schema guards, process locks,
  atomic writes, backups, and corrupt-file recovery. A state facade now reads
  and writes playback, legacy brightness, upload history, and application
  timestamp files at explicitly supplied paths.
  Overlay normalization and transactional Face/readout updates now match
  captured Python fixtures, including first-run defaults and corrupt-file
  fallback. Newer embedded Face schemas remain protected from fallback or
  overwrite. Settings symlinks retain the target's locks/backups and are not
  replaced by atomic writes.
  Gallery favorites/tags now use the same locked store, preserve extension
  fields and favorite ordering, enforce the reference's Face/tag/ASCII-storage
  budgets, and normalize with captured Unicode 16 full case folding. There are
  54 captured Python normalization fixtures plus persistence/schema tests.
- `lumi-sensors`: initial Linux `/proc` and `sysfs` CPU, memory, frequency,
  temperature, disk/swap, and clock sampling, plus a deterministic scheduler
  core matching
  SensorHub provider cadence, active update intervals, preview leases, stale
  cutoffs, provider precedence, and history behavior. Native Linux sampling and
  a low-cost clock-only provider implement the scheduler interface, with a
  shared background runner that activates lazily, wakes on requests, and joins
  cleanly on shutdown. Provider I/O runs outside the snapshot lock and samples
  are timestamped at completion; a stalled-provider test protects UI responsiveness.
  The optional NVIDIA UUID/temperature provider uses the
  existing three-second process timeout, bounded subprocess output,
  and the first valid GPU as the generic temperature alias.
  The optional lm-sensors provider preserves chip/feature insertion order,
  representative CPU/GPU temperature preferences, and detailed temperature keys.
- `lumi-service`: version 1 control API wire contract, bounded newline JSON
  framing, current operation validation, special endpoint parameter rules,
  response/progress envelopes, error bounds, and a FIFO 32-operation queue
  whose bounded per-request progress streams keep accepted work owned
  independently of client connections. It also binds
  a private Unix socket after taking the exclusive service lock and includes a
  client loop for streamed progress, final results, API mismatch, and timeout
  handling, plus a v1-compatible metrics snapshot serializer with channel and
  response-size limits. Its generic local owner loop handles `ping`, metrics,
  performance, shutdown policy, bounded operation dispatch, progress delivery,
  apply timings, and idle ticks. Queued uploads pin nonempty regular inputs before acceptance and
  retain their descriptor until execution completes, even after client exit.
  A panel session core now ports lazy connection, power/backlight distinctions,
  explicit wake, shutdown policy, status, and five-second reconnect delays.
  An `OwnerSession` executor now connects that core to live Face rendering,
  saved selections, timestamps, stored-media playback/list/capacity/delete,
  resume-after-delete, overlay enable/disable, and transactional Face apply with
  rollback. Shared sensor handles serve the metrics endpoint without owning
  the worker's lifetime. Remaining operation adapters are listed below.
  Image/raw-video uploads, a bounded 128-entry upload-reuse cache, atomic local
  preview copies, and local bitmap restoration are connected and tested through
  fake panels. Failed transfers retain the last good local media copy.
- `lumi-app`: a development `lumi-rust` executable now joins the owner, native
  serial factory, settings, library, sensor hub, local API, and SIGINT/SIGTERM
  shutdown. Process-level tests use a temporary HOME/socket and a nonexistent
  serial path; status, metrics, measured performance, and graceful shutdown
  pass without opening hardware. Core device CLI commands, image upload, offline
  font/catalog browsing, and Face apply/reset/defaults/import/export/duplicate
  are present. Face flags preserve saved options and portable selected fonts.
  Performance reporting, cache inspection/clearing, local-media listing, and
  daemon idle-image options are connected. Idle restoration is tested as a
  fallback, preserving saved playback and application timestamps.
  CLI parity remains incomplete; this binary is not installed over Lumi.
  Bounded shared performance recording exposes process CPU/RSS/context switches,
  operation durations/failures, and owner tick durations through the v1 endpoint.
- `lumi-ui`: desktop foundations now use pinned egui/eframe 0.33.3, including
  the native window host with X11/Wayland and platform accessibility integration.
  A desktop controller is now connected to the executable's `gui` command.
  It runs file operations and device requests on separate background clients,
  renders coalesced previews as typed pixel buffers, and preserves search/filter
  state during refresh. Gallery controls include offline fonts, accents, backing
  colors/opacity/geometry, favorites/tags, import/export, duplicate, and reset.
  The editor provides layer mutations, undo/redo, grouping, property editing,
  saved-copy and conflict-checked overwrite, and save/apply feedback. Save errors
  retain drafts; a successful save remains reported as saved if applying fails.
  Imported Faces pass asset and mask-budget inspection before publication.
  Gallery search/category/favorite/tag predicates, selected Face controls,
  first-run preferences, bounded background IPC/progress, and latest-selection
  apply coalescing have headless tests. Changing controls returns actions rather
  than doing device I/O on the UI thread. The native host compiles on Rust 1.88;
  The integrated desktop/editor draw in isolated headless tests. Full media,
  native
  file picking, visual polish, and accessibility qualification remain. This is
  still a development GUI; no physical display or panel was used to qualify it.

The native Media screen now browses stored images/videos, reports capacity,
plays selected files, confirms individual deletions, and uploads images with
rotation/name/progress controls. Library/upload responses are kept separate
from device status, and file lists carry their media type to prevent stale-tab
actions. Source-video conversion/positioning and media previews remain open.

The native Overlay screen now supports existing layout selection and individual
sensor source, position, size, colors, background opacity, and MHz/GHz controls.
Drafts remain local until explicit Apply, with reload and stale-edit protection.
Previews use the bounded render worker. The owner validates and preflights before
changing the panel, commits only against unchanged settings, and restores the
saved visual after persistence failure. Transport failure retains saved settings
for recovery. Sensor discovery now leases the shared sampler for a bounded scan
and lists source channels without starting another panel owner. Discovery leases
expire when unused. Overlay previews use shared service metrics and refresh
periodically; offline hardware readings remain unavailable, while local clock
previews continue. Face gallery/editor previews retain the reference's fixed
sample values and render only when selections or edits change. Periodic rendering waits for pending work instead
of continually superseding a slow response. Remaining setup controls and preview
resource qualification is still open. Minimized windows now pause periodic
preview work and resume it on return without applying a Face.

The editor now has a preview canvas with authored-layer handles, a snap grid,
drag-on-release commits, keyboard nudging, and undo/redo/reordering shortcuts.
Group anchors preserve their internal origins. A headless pointer-and-keyboard
test performs a drag and Ctrl-Z through the actual egui interaction path.
Structured layer forms now cover authored coordinates/variables, readings, text,
colors, image dimensions, per-layer background/border controls, and searchable
embedded/Face font selection. Default appearance/timing controls support font,
backing, MHz/GHz, AM/PM, and clearing a refresh override in one undoable change.
Viewing all packaged layers is tested to preserve their drafts and documents.
Per-layer fonts retain license metadata and reuse matching assets. Palette and
variable dialogs now retain invalid drafts, validate named references, and reject
duplicate names/nonfinite numbers. Existing reusable groups can be inserted with
one undoable change. Further editor visual/accessibility qualification is open.

Current automated validation: **295 Rust tests pass** (plus a separately run optimized-release staging check) and strict workspace
Clippy passes. These tests cover the new Rust modules; they do not yet replace
the existing Python test suite or exercise the physical panel.

The workspace requires Rust 1.88 because its current image/compression
dependencies require that compiler. All targets also pass a locked dependency
compatibility check on 1.88.0; the current full test run uses stable Rust. CI now includes stable and 1.88.0 native test jobs, with strict
Clippy and formatting checks on stable.

Remote CI is currently blocked: an explicit workflow dispatch was rejected with
HTTP 422, “Actions has been disabled for this repository.” Repository permission
inspection nevertheless reports Actions enabled, and the workflows report
active. No remote checks or successful CI runs are claimed. Local native tests,
static analysis, minimum-compiler checks, and clean-archive tests remain the
available evidence until the GitHub restriction is resolved.

A clean Git source archive of `528878a` passed all 213 tests at that checkpoint
with Cargo offline and all features enabled, including embedded resources and
loopback TLS tests. This did not execute Python or contact a physical panel.

The latest full workspace run and strict Clippy include all workspace features,
including the native desktop dependency path. Cargo resolver 3 keeps newly
resolved dependencies compatible with the declared minimum compiler; the GUI
dependency graph required selecting a Rust-1.88-compatible UUID release.

## Known parity gaps

- Packaged-Face renderer parity now passes 34 default RGBA/mask captures and
  8,160 full pixel/panel-payload variants. Text shaping, hinted rasterization,
  bearings, widget-layer painting, anchors and one-pixel borders are independently
  covered. Analog/arc/spark now additionally pass 768 complete independent layouts
  using primitives qualified against 4,352 masks. Wider borders also have 2,048
  independent masks and 720 extra text-layout captures. Unusual custom
  layouts, additional image decoders and color profiles still need reference coverage.
- The native GUI still needs production desktop qualification and an exact clipping / mask golden harness,
  or on-panel visual qualification. Its frame-refresh and clock-boundary
  policies are connected to the owner executor and tested through fake panels;
  no production Rust daemon executable is installed.
- The Rust settings store supports playback/activity and overlay schemas, and
  the development executable connects the existing default paths. The complete
  restore workflow still needs qualification. State validators
  still need exhaustive Python ISO timestamp fixtures. Application names and
  identifiers use a Rust Unicode 16 printability table captured from the Python
  reference, including private-use and separator rejection.
- The Rust SensorHub runner is connected to the live Face controller and owner
  executor, with separately cloneable service snapshot handles.
  Default providers now include lm-sensors and NVIDIA. Another 768 independent
  captures qualify channel/feature preferences, first-chip aliases, duplicates
  and malformed readings bit-for-bit. Hardware and preview UI qualification remain.
- USB reset/cooldown recovery and startup retry are implemented through the
  isolated Linux syscall boundary, but have not been tested on the physical
  panel. ACK and timing logic also has only fake-I/O coverage. Full restoration
  after reconnect has fake coverage for local images and all built-in legacy
  selections and idle-image fallback; physical restore gates remain.
- The owner executor still needs complete performance
  fine-grained renderer/transport diagnostics, and the remaining native conversion/cache parity gates. The service
  loop/executor have not yet been exercised together on
  the physical device. Remaining CLI commands,
  release desktop integration, and the remaining desktop workflows
  are still missing. Explicit reset/re-enumeration and manual-port recovery are
  connected in the factory but need physical qualification.
- Native H.264 encoding now produces independently decoded MP4 samples, but
  other source codecs, GIF disposal/transparency, positioning, complete cache parity, and
  scaled-image pixel parity remain. Physical playback of native codec output
  has not been proven. The installed Python app still uses FFmpeg/libx264;
  the native media path must pass its remaining gates before replacing it.
- Existing settings, media, Faces, favorites, tags, and applied state have not
  been migrated or tested from a clean account. The native installer core/runtime exist but full OS activation/migration and a
  native package install/upgrade still need qualification. Python remains in the
  reference source tree and installed stable app; the native package has none.

## Immediate next gates

1. Keep the exact default and 8,160-variant renderer gates green while expanding
   custom-layout, wider-border and legacy primitive qualification.
2. Expand unusual custom-layout and wider-border qualification, finish
   channel alias fixtures, and complete reconnect/idle-image restoration.
3. Complete native source-video conversion, GIF edge-case qualification,
   positioning, and client conversion-cache integration; retain live overlays
   during preparation and qualify outputs on the supported physical panel.
4. Finish CLI parity, fine-grained diagnostics, and resource discovery; extend
   isolated process tests before production hardware testing.
5. Build the desktop GUI around the qualified Rust models, preserving all
   existing gallery/editor/media/setup workflows and accessibility behavior.
6. Keep the existing installer and live Lumi untouched until all parity,
   restore, package, and hardware gates in the full plan pass.

## Candidate text rasterizer qualification (2026-12-05)

A test-only safe FreeType/HarfBuzz backend matches 864 independent Pillow masks
across all twelve bundled fonts, three sizes, twelve strings, and both
file-default and named Regular instances. Cases cover clocks, telemetry,
kerning/ligatures, accents, combining marks, Arabic and Hebrew. The committed
font hashes, mask hashes and dimensions are checked by Rust without Python.
An initial Rustybuzz shaping prototype differed in three of the 432 file-default
cases; it was not added as a dependency. Production rendering remains fontdue:
full Face geometry/composition, mixed-direction runs, runtime named-instance
discovery, bounded caches and performance must pass before switching. System
FreeType/HarfBuzz are currently test dependencies and follow the accepted
third-party library scope. See `rust/renderer/fixtures/text-reference/REFERENCE.md`.

Native named-instance discovery now validates bounded fvar records and resolves
Regular names and axis coordinates through the font's name table. All 864
captured masks still match when the candidate uses the runtime parser instead
of fixture-provided selections. Truncated, excessive and invalid tables reject
without panics; static fonts and unknown names remain distinguishable from
malformed input. Production fontdue rendering is still unchanged.

Text measurement now uses fontdue's metrics-only API instead of allocating and
rasterizing discarded glyph bitmaps. All 34 captured comparison frames, their
difference images and all 34 masks are byte-identical to the previous Rust
output. Five alternating release benchmark runs (510 catalog frames each)
measured median 0.7977 to 0.7690 ms/frame, about 3.6% lower, with overlapping
peak RSS ranges (48,496–48,768 vs 48,568–48,828 KiB). This is a short synthetic
renderer measurement, not a device/application latency claim. All 320 workspace
tests, strict Clippy and Rust 1.88 checks pass; dependency audit retains zero
known vulnerabilities and six unmaintained warnings.

An isolated native text integration prototype now matches all 34 full stable
Face frames and all masks byte for byte, after correcting clock fitting,
half-pixel background placement, and one-pixel ellipse outlines. The prototype
is not the production renderer: resource bounds, error handling, mixed-direction
layout, caches and performance still need qualification. The one-pixel border
component is independently checked against 2,048 captured shapes before its
separate integration; wider borders remain open.

The candidate rasterizer now returns errors for invalid fonts/sizes, excess
text/glyphs and oversized bitmaps/masks, and limits cached masks to 32 entries
and 16 MiB. Font bytes remain owned and native handles stay local to a decode,
so the font/cache object remains Send without a custom unsafe implementation.
All 864 independent mask captures still pass with the hardened test-only code.
An empty native HarfBuzz buffer is checked before the wrapper's slice accessors;
this avoids an upstream-wrapper debug abort caught during qualification. Empty
text, oversized inputs, cache hits/eviction and retained mask ownership are
covered. Production rendering is not switched by this qualification step.

Mixed-language qualification now covers 948 masks, adding unmodified licensed
DejaVu/Noto test fonts with actual Arabic, Hebrew and Devanagari glyphs. The
initial candidate failed 39 mixed-language cases. Rust Unicode bidi and script
run resolution closes those cases while retaining the existing 864 matches.
Explicit embedding/isolate controls, numbers, punctuation, combining marks and
mixed LTR/RTL/Indic text are included. This remains targeted test-only coverage.

Bearing/baseline offsets now match all 948 captured text cases. The widget text
painter also matches 5,000 captured RGBA bitmap operations, including transparent
and partially opaque targets. An isolated integration of the hardened backend
and this painter retains exact equality for all 34 Face captures. Its first
benchmark used less memory but ~9% more renderer time; a bounded completed-text
tile cache removed that measured regression. Five alternating release runs
measured 0.7606 ms/frame for the earlier metrics-only renderer and 0.7519 for the
candidate, with peak RSS 48,600–48,800 vs 31,920–32,260 KiB. This is a short,
warmed, fixed-catalog workload; dynamic text, cache invalidation and integration
regressions still need checks before enabling the candidate in production.

The candidate now passes a strict 8,160-case pixel/panel-payload matrix across
all packaged Faces, bundled fonts, MHz/GHz, 12h/24h and ten ordinary/extreme/
missing metric cases. The matrix initially found 40 Orbitron/Glass Glacier
failures; a safe FreeType-advance callback fixes the one-unit rounding drift.
The text mask suite adds that string (949 captures total). The committed
Rust-only `compare_font_variants` gate verifies source hashes, full coverage,
RGBA and BGRA-plus-mask payloads, and exits unsuccessfully on any mismatch.
It passed in the isolated integration; the main production renderer is still
fontdue and has not been represented as passing that new gate. All 323 workspace
tests, strict Clippy and Rust 1.88 checks pass for the qualification changes.

## Native text renderer integrated (2026-12-05)

The qualified FreeType/HarfBuzz backend is now the default renderer in the port
branch; fontdue and its older ttf-parser dependency were removed. All 34 stable
Face RGBA/mask captures and 8,160 font/unit/clock/metric pixel/payload variants
pass from the actual branch, not only the isolated prototype. The 17 catalog
hashes were taken directly from independent stable reference captures. CI is
configured to enforce both strict gates when repository Actions becomes available.

A further 650 independent 64×64 widget captures cover every anchor, clipped
negative/edge placements, transparent/partial/opaque underlays and text backing,
one-pixel borders, and replacement of font bytes under the same asset name.
They pass forward and backward through repeated cache eviction. Completed text
tiles are bounded to 128 entries/16 MiB and keyed by complete widget content,
resolved text, actual font-byte identity/style and panel dimensions. Mask caches
remain bounded separately. Font native handles remain local to a decode.

All 324 workspace tests, strict all-target/all-feature Clippy and Rust 1.88 checks
pass. The active desktop dependency graph's notice collector succeeds (316
dependency notice files). Cargo audit reports zero known vulnerabilities and
five unmaintained warnings after removing the old parser. Arch runtime dependencies
now explicitly include FreeType and HarfBuzz; these permitted third-party
libraries do not add Python or Lumi-owned unsafe code. The installed Python
application and physical panel have not been replaced by this change.

## Dynamic renderer resource qualification (2026-12-05)

The first exact renderer took 3.277 ms/frame in a changing-clock/readout stress
workload, versus 0.765 ms for the earlier, pixel-inexact fontdue implementation.
This was found before installing the port. Native font faces now stay in a
bounded thread-local cache (eight faces, 32 MiB source-byte budget); no native
handle moves with a Font or crosses rendering threads. Masks and completed text
tiles evict least recently used entries, preserving their existing count/byte
limits. The layer painter reuses one panel-sized scratch buffer, clears its
previous painted bounds, and clears everything after an error or size change.
Duplicate font hashing and repeated metric-string formatting on misses were
also removed. A larger per-size/shaper cache cost about 6 MiB for little benefit
and was not retained.

Five alternating release runs over 510 frames each, changing clocks, CPU
frequency and CPU temperature, measured the final native renderer at 0.9037
ms/frame versus 1.5837 for the stable Python renderer: about 43% less time. Peak
process RSS was 35,168–35,720 KiB versus 80,660–81,140 KiB, about 56% lower.
The earlier pixel-inexact Rust renderer remains faster in this stress case
(~0.77 ms/frame); that tradeoff is retained explicitly rather than concealed.
These are synthetic renderer-process observations, excluding GUI/device I/O
and wall power, not a claim about application power or panel latency.

All 328 workspace tests, strict Clippy and Rust 1.88 checks pass. Both exact
gates still pass (34 default frames/masks and 8,160 pixel/payload variants).
Additional checks cover native-cache source bounds/eviction, counter wrap,
Font movement between threads with independent stable pixel hashes, scratch
cleanup after a partial paint failure, size changes and retained pixel ownership.

## Shared image sampling and widget parity (2026-12-05)

The qualified pixel samplers now live in a small shared lumi-resample crate,
used by media and rendering without coupling those larger components. A new
396-case RGBA resize corpus exposed Pillow 13's adaptive vertical-first filtering
for strongly asymmetric reductions. The bounded sampler now preserves that
pass order without copying the entire source. Existing media fixtures still pass.

All 3,900 independent complete image-widget captures match: natural/falsy size
defaults, fractional sizes/positions, clipped center/northwest placement, mixed
axis scaling, transparent/partial/opaque underlays, and both compositing modes.
This fixes the asset path's previous 1×1 default, differing filters, fractional
origin rounding and legacy alpha-paste truncation. Face assets retain only the
visible sampled region; caches stay bounded. Both paths check source geometry
from headers before allocating decoded pixels.

Conversion cache revision is now rust-native-4, so valid older conversions with
different sampling semantics are rebuilt; regression checks include versions
1–3. All 331 workspace tests, strict Clippy and Rust 1.88 checks pass. The strict
34-frame and 8,160-variant gates remain exact. Active dependency notices collect
successfully (317 files), including the shared sampler's Pillow attribution;
audit retains zero known vulnerabilities and five unmaintained warnings.

## Native alpha4 clean-package qualification (2026-12-05)

The refreshed pinned-source candidate builds in a fresh official core/extra
Arch chroot. It passes all 331 tests and both exact renderer gates, and installs
inside that isolated build environment. The 9,094,578-byte clean artifact has no
Python payload; extracted help and read-only no-device diagnostics pass with an
empty profile and no helper PATH. No development RPATH/RUNPATH is embedded.
The remaining namcap SPDX-data issue disappears with a private read-only current
identifier list; runtime dynamic-library/tool warnings are retained. This closes
the clean-build gate, not official repository acceptance, host activation or
physical playback. The installed stable application is unchanged. See
`RUST_PACKAGE_QUALIFICATION.md` for hashes, versions and scope.

## Native legacy drawing integrated (2026-12-05)

Native analog clocks, arc gauges and sparklines now use reference-compatible
integer lines, polygons, ellipses and curved joins. Four fixed-seed independent
mask corpora cover 4,352 primitive shapes, and 768 complete RGBA widget layouts
cover geometry, gradients, clipping, history and layer composition. The native
path previously blended individual primitives and approximated thick lines and
spark fills; it now overwrites within each widget and composites its completed
layer once. All expected hashes originate in the stable reference application.

Non-finite/excessive geometry and ellipse-width overflow are explicitly bounded.
The existing production owner and user settings are untouched. This milestone
does not resolve the frozen physical panel, qualify every custom layout or
complete the full Rust port. See `rust/renderer/fixtures/DRAWING-REFERENCE.md`.

## Wider text borders integrated (2026-12-05)

Native wider outlines now match 2,048 additional independent rounded-shape
masks. Another 720 complete text layouts supplement the original 650 and run
forward/backward through the same cache. Reference rectangle/ellipse fractional
bounds and thick-edge extension are preserved, including cache dirty bounds.
The qualified helper is bounded; extreme legacy geometry retains a fallback.
All expected data comes from the stable application, without regenerating it
from Rust. See `rust/renderer/fixtures/ROUNDED-REFERENCE.md` for scope.

## Temperature alias reference qualification (2026-12-05)

512 stable lm-sensors captures and 256 NVIDIA captures now pass native parsing
and classification tests. Every output key, unit and value/rate binary64 bit
pattern matches, including ordered preferences, duplicate identities, malformed
features and clamped out-of-range rates. No production sensor code changed.
Capture used mocked NVIDIA output; tests invoke no telemetry helper or panel.
See `rust/sensors/fixtures/REFERENCE.md` for scope and capture provenance.

## Full-panel RGB resize qualification (2026-12-05)

The full-bitmap path now uses the shared integer bicubic sampler. Another 384
complete independently captured BGRA outputs qualify alpha-drop order, source
rotation, enlargement/reduction/mixed-axis resize, panel orientation, channel
order and sampling tile seams. The RGB accessor borrows source pixels directly,
avoiding a full-source RGBA copy; source/output geometry and intermediate rows
remain bounded. Existing RGBA and codec references are retained. Stored-image
thumbnail/JPEG parity, other decoders/profiles and hardware playback remain open.
See `rust/media/fixtures/SCALED-BITMAP-REFERENCE.md` for the corpus.

## Stored-image thumbnail input qualified (2026-12-05)

Another 64 complete independent RGB captures now qualify stored-image thumbnail
pixels and dimensions, including integer reduction, fractional reduced boxes,
large/odd/tall/wide inputs, alpha-drop order and four rotations. The shared
sampler adds 768 independent integer-block reduction captures. The native path
now uses reduction-gap-two plus integer bicubic sampling; no full-source RGBA
copy is required. JPEG bitstream/appearance, arbitrary decoder/profile and
physical playback qualification remain distinct gates. See
`rust/media/fixtures/STORED-THUMBNAIL-REFERENCE.md`.

## Native VP9 input integrated (2026-12-05)

The shared decoder now dispatches fixed-size 8-bit 4:2:0 VP9 profile zero in IVF,
WebM and Matroska to pinned `rusty_vp9` 0.3.0. All 72 independent comparisons
across 18 synthetic sources match exactly, including hidden superframes,
reference replay and VFR. Native preview and leased AVC output run through the
actual client paths. All subframes are header/geometry/size checked before
queueing; errors/panics latch and inputs retain packet/byte/time bounds.

The dependency has no C build/transitive dependencies; its third-party Rust
SIMD remains behind safe API/runtime detection. A fresh audit reports zero
known vulnerabilities and five existing unmaintained warnings. A real isolated
Media window displayed `hidden.webm`; this opened no panel or production owner.
See `rust/media/fixtures/vp9/REFERENCE.md` for exact limits and unresolved gates.

## HEVC Main-profile input integrated (2026-12-05)

MP4 hvc1/hev1 and Matroska HEVC now dispatch to a guarded Main-profile driver
using pinned Rust-only `rusty_h265`/accel 1.0.0 with default SIMD disabled.
36 independent comparisons across nine synthetic streams match pixels, PTS,
durations, CFR, positioned output and preview. The trim corpus caught a packet
versus presentation-gap duration error; Matroska default duration rounding was
also corrected without changing existing media reference output. Conversion
revision 5 rejects reuse of valid earlier revision 1/2/3/4 outputs.

Before allocation, SPS geometry/format/reference memory is bounded; parameter
arrays, NAL lengths, picture counts and decode time are bounded as well. Native
preview and leased AVC preparation pass, and the isolated desktop displayed the
B-frame fixture. Errors latch instead of replaying failed packets. The omitted
accel-crate license is embedded from its exact upstream commit with existing
identity/hash checks. No production owner or user settings changed. Main10,
other formats, migration/package/hardware gates and Python removal remain open.
See `rust/media/fixtures/hevc/REFERENCE.md` for precise scope.

## Native alpha5 clean-package qualification (2026-12-05)

The checksum-pinned 5a9b886 source passes a clean exported-checkout run of all
356 Rust tests. Its alpha5 package also passes all 356 tests and both exact
renderer gates in the clean official Arch chroot, with 320 dependency notices.
The extracted executable works with a new HOME/nonexistent PATH for read-only
help/fonts/Faces/diagnostics and has no Python payload or embedded RPATH.
Current SPDX data in a private read-only namespace removes the package checker's
stale Ubuntu-font identifier error; dynamic loader/tool warnings remain.
The host package was not replaced. This qualifies a build and extracted runtime,
not full installation/migration, additional codecs/profiles or physical playback.
See `RUST_PACKAGE_QUALIFICATION.md` for artifact hash, environment and limits.

## Fixed-point video scaler candidate (2026-12-05)

A qualification-only Rust scaler now matches 399 independent complete gray/I420
resizes, including left/centered chroma phases and the reference's x86 rounding.
Clipped/empty regions are checked against the independent complete pixels.
Intermediate rows remain bounded and malformed/unqualified cascades are rejected
before output allocation. The code calls no C/FFmpeg/Python helper and retains
the reference permission notice. Native transcode now uses this sampler after
192 complete codec-specific scaled/rotated comparisons passed. Positioned
video composition also uses it after 64 independent clipped/scaled/rotated
captures passed; GIF retains its previous separately qualified path. Main10 raw
prototype decoding is exact on its initial clip, but precision must survive the
full resize/composition pipeline before it is exposed in the app.
See `rust/resample/fixtures/SWSCALE-REFERENCE.md`.

Native transcode integration validation: complete workspace tests, strict
all-target/all-feature Clippy and Rust 1.88 all-target/all-feature checks pass.
The host installation, service ownership and user profile were unchanged.

## Container rotation and positioned scaling follow-up

The native transcode path additionally passes twelve independent complete
MP4 display-matrix cases (90/180/270 degrees), with unequal-axis resizing and
zero/90-degree user rotation. These extend the 192 transcode captures to 204.
Positioned composition passes 64 independent complete clipped/scaled/rotated
video captures, and the full 73-test media suite passed after its integration.
Matroska projection metadata and other arbitrary transforms remain gates.

## Initial AV1 decoder qualification (external only)

A separate project at `/home/sam/dev/lumi-av1-qualification` pins
`rusty_av1d = 1.3.0` with default features disabled and only `bitdepth_8`.
Its safe-API probe forbids owned unsafe code and matches independent FFmpeg
I420 bytes for 54 displayed frames across two synthetic IVF clips. Stable and
Rust 1.88 checks pass. No AV1 dependency or dispatch was added to Lumi yet.
Bounded container/OBU guards, memory/progress limits, timestamps/hidden frames,
grain, CFR/scale/preview captures, notices, audit and package qualification
remain required before integration. This does not complete AV1 support.

## Native AV1 integration (2026-12-05)

The external prototype above has been followed by native dispatch through IVF,
WebM, Matroska and MP4. Twenty source/container variants pass complete decoded
pixels/timestamps and four prepared-output comparisons each. The alt-ref source
has 22 hidden updates and 22 show-existing frames according to independent
FFmpeg trace headers. Film-grain output is exact on its captured clip.

The decoder is pinned to rusty_av1d 1.3.0 with default assembly features disabled
and only bitdepth_8. Safe API calls add no owned unsafe implementation. Bounded
packet/OBU/configuration guards, single-thread/picture-area limits, timing and
identity checks, deadlines, progress bounds and fused errors protect integration.
Main10/monochrome and mismatched dimensions are rejected cleanly. See the corpus
REFERENCE.md for exact scope and remaining profile/color/container gates.

Full workspace: 367 passed, one explicit optimized-release staging check ignored.
Strict workspace all-target/all-feature Clippy, Rust 1.88 and headless checks pass.
Native dependency notice collection succeeds with 334 files, including the pinned
MIT safe-API attribution and missing atomig-macro root licenses. Fresh audit has
zero known vulnerabilities and six unmaintained warnings: chrono, paste,
ttf-parser, zbus_names, zvariant and zvariant_derive. Paste is new to this graph;
this warning is recorded rather than treated as a vulnerability-free maintenance
claim. Native source/runtime installation and hardware validation remain open.
The isolated AV1 grain.mp4 preview window was captured and inspected; its
Disconnected/error status is expected because owner startup was disabled.
The host stable owner, personal settings and package were unchanged.

A clean Git-export checkout of the AV1 integration also passes all 367 workspace
tests with locked/offline Cargo. All MP4 reference inputs are explicitly tracked,
including files otherwise excluded by the repository-wide media ignore rule.
Evidence and the export path are retained in the local qualification directory.

## Precision-preserving ten-bit sampler (2026-12-05)

The shared sampler now provides a bounded ten-bit-plane-to-eight-bit-region
helper with 252 independent complete I420 captures and clipped-region dither
checks. Horizontal filtering retains ten-bit precision, single-tap vertical
filters use the reference's special alignment, and the final ordered dither
preserves global row/column and U/V phases. Unchanged-geometry conversion has
its separately captured common-plane dither behavior. The original 399 gray/
eight-bit captures still pass after the shared one-tap alignment correction.
Invalid samples, regions and phase combinations are rejected; sampled rows
retain the four-MiB cache bound. No owned unsafe/C/Python implementation was added.

Full workspace: 369 passed with the one explicit release-staging test ignored;
strict all-target/all-feature Clippy and Rust 1.88 checks pass. Existing complete
codec/transcode/position references remain green. Detailed provenance and limits
are in `rust/resample/fixtures/SWSCALE-REFERENCE.md`.

This helper is not yet connected to decoding/playback. Main10 remains disabled
until precision survives scheduling, rotation, resizing, preview and positioned
composition. HDR tone mapping, arbitrary color metadata and physical playback
are not established by these plane captures. The host stable owner is unchanged.

## Complete HEVC Main10 preparation path (2026-12-05)

The scheduler and decoded-frame envelope now preserve the payload's precision.
The HEVC decoder exposes native u16 cropped planes through an internal precision
view; its existing eight-bit API rejects ten-bit output explicitly and once.
App preview, plain preparation and positioned preparation use the precision view.
Eight-bit paths retain their existing allocation and transformation behavior.
Ten-bit samples remain u16 through container rotation and are quantized only by
the qualified final sampler, including dither phase in clipped regions.

Fifteen MP4/Matroska sources pass ninety independent complete comparisons of
raw decoded ten-bit pixels/timing/durations and five prepared eight-bit outputs.
The corpus includes lossless ten-bit gradients, cropped CTBs, B frames, VFR,
edit trimming, both hvc1/hev1 tags, real clockwise 90/180/270 display matrices,
and odd projected widths. First/animated preview and leased H.264 preparation
pass for three combinations. A real isolated window displayed the rotated
Main10 test clip correctly, with owner startup disabled.

The VFR source exposed a shared MP4 demux-duration defect. CTTS tracks with
multiple STTS runs now derive known durations from adjacent presentation times,
while fixed single-run tracks keep their stored durations across edit gaps.
Cache revision 7 excludes conversions from before this correction. All existing
AVC/HEVC/VP8/VP9/AV1/GIF references remain green. Full workspace: 373 passed,
one explicit release-staging test ignored; strict Clippy, Rust 1.88 and headless
checks pass. The dependency graph and host installation were unchanged.

Rotation evidence correction: the prior AVC matrix fixture command did not
retain metadata in this FFmpeg version, so the old twelve comparisons were
unrotated and did not prove the claimed rotation coverage. The fixtures were
regenerated using input display_rotation, independently verified with FFprobe,
and the native test now explicitly asserts each expected matrix rotation before
comparing complete bytes. The twelve corrected comparisons pass. Earlier
rotation claims in this historical ledger must be read with this correction.

See `rust/media/fixtures/hevc-main10/REFERENCE.md` for provenance/limits.
Main10 does not imply HDR tone mapping or exact RGB preview color qualification.
AV1 high bit depth, other profiles/metadata, cascaded/extreme scaling, broader
fuzzing, current packaging and physical playback remain release gates.

## AV1 ten-bit preparation and current owner state (2026-12-06)

AV1 now enables the dependency's Rust bitdepth_8/bitdepth_16 paths while keeping
all default assembly features disabled. The precision dispatcher reads owned
u16 planes through the safe API, validates byte strides/extents and sample
bounds, and passes them through the already qualified scheduling/rotation/
resizing/position pipeline. A fixed-size 8→10-bit stream-change test verifies
one latched error rather than mixed-format output; the legacy eight-bit decoder
view still rejects ten-bit frames explicitly.

Twenty-one source/container variants pass 126 independent complete comparisons,
including ten-bit lossless gradients, hidden/show-existing frames, film grain,
VFR, a true MP4 display matrix, odd projected widths, CFR and preview timing.
First/animated preview plus leased H.264 preparation and decode checks pass for
three combinations. The isolated grain WebM window was inspected. The capture
harness now waits for pending file/device/picker jobs, after an earlier capture
showed a dimmed busy window; this qualification-only change prevents overstating
final preview readiness. The idle capture shows the preview and normal controls.

The complete workspace passes 377 tests with the explicit optimized-release
staging check ignored. Strict Clippy, Rust 1.88 and headless checks pass; native
notice generation collects 334 files. Dependency versions/audit findings are
unchanged (zero known vulnerabilities, six unmaintained warnings at the last
fresh audit). HEVC Main10's preceding clean Git export passed all 373 tests
locked/offline. Exact RGB preview color, HDR, other profiles/color metadata,
current package install/upgrade and physical playback remain gates.

A read-only hardware recheck found the installed stable owner now reporting
ready after a later host reboot; continuing overlay transfers have some color
replies. Native service-status attachment confirms the same state without
launching another owner. The cause and visible-output recovery are unproven.
No service handoff, settings/media change or new power/reset action was made.
A fresh private eight-hour read-only performance monitor is running. Its first
two samples are ready with no monitor errors; this is not a completed soak or
proof of visible updates. See MAINTAINER_ISSUES.md and HARDWARE_VALIDATION.md.

## Alpha6 package and clean-export checkpoint (2026-12-06)

A clean Git export of the AV1 ten-bit integration passes all 377 workspace
tests locked/offline, with every codec fixture tracked. Native alpha6 pinned to
deb3239 then built in the synchronized official core/extra Arch chroot and
passed the same 377 tests, 34 exact default renders, 8,160 exact pixel/wire
comparisons, desktop validation and empty-profile diagnostics. The extracted
binary passes help/fonts/Face listing/diagnostics with an empty PATH/private
HOME and the explicit offline release-staging check. Its payload contains no
Python and has no FFmpeg linkage or ELF RPATH/RUNPATH. There are 334 dependency
notices plus a manifest. Pinned SPDX 3.27.0 removes the outdated namcap identifier
error in a private namespace; loader/dlopen/tool warnings remain. Three generated
GL panic-source paths explain the srcdir warning and are not runtime dependencies.
See RUST_PACKAGE_QUALIFICATION.md for artifact hash, environment and limits.
The host stable package/owner were not replaced. This is not full-port,
physical-playback, reproducible-byte or official-repository acceptance evidence.

## Completed existing-owner observation (2026-12-07 UTC)

The private eight-hour native read-only monitor finished with completed=true,
481 samples, all owner states ready, zero monitoring errors and elapsed
28,800.006 seconds. The installed Python rc20 owner still reports ready in a
fresh status check. This establishes the recorded existing-owner status/API
behavior over that interval, not visible clock/video updates, a cause/fix for
the earlier freeze, or Rust production-owner playback. Raw JSONL retains private
Face metadata and is not committed; only these aggregates are public. Current
physical/visual gates remain in HARDWARE_VALIDATION.md.

## Shared native JPEG qualification (2026-12-07 UTC)

Media preparation and both Face image-loading paths now share lumi-image.
Its pinned pure-Rust libjpeg-turbo-rs decoder matches all 360 independent
Pillow RGB and RGBA captures, versus 140/360 for the preceding native decoder.
The corpus covers odd/tiny dimensions, sampling, qualities, progressive,
grayscale and CMYK images. All 16 quality-92 stored JPEG encodings match the
complete Pillow files byte for byte; 36 JPEG widget canvas comparisons pass.
Caller dimension/output limits and independent compressed-input, scan and
codec-workspace limits remain enforced. Unqualified non-eight-bit JPEGs retain
the preceding Rust image path. This removes a demonstrated pixel/encoding
parity gap without introducing a C codec or Python runtime.

Exact damaged-JPEG acceptance remains a gate: Pillow accepts some inputs without
an outer EOI and rejects others that native decoders tolerate. A blanket EOI
check would itself cause regressions and was not retained. The independent
observations and qualification limits are recorded alongside the JPEG fixtures.
This checkpoint does not establish all image/media/preview or full-port parity.

The JPEG checkpoint passes 383 workspace tests (one explicit release-staging
test ignored), strict workspace Clippy, all-target Rust 1.88 and headless
checks. All 34 default render/mask comparisons remain exact. The native notice
collector succeeds with 335 dependency files; a fresh audit reports zero known
vulnerabilities and the same six unmaintained notices. Twenty-four additional
independent stored-image pipeline captures match decode/rotation/thumbnail/final
JPEG bytes end to end. Conversion cache revision 8 invalidates older prepared
outputs, including image positioning affected by JPEG pixel corrections.

## AVI native-container checkpoint (2026-12-07 UTC)

The native dispatcher now recognizes RIFF AVI and indexes VP8, VP9 profile-zero
and eight-bit AV1 packets without a helper process. Packet data stays on the
pinned seekable descriptor; input size, chunk/stream/packet counts, packet sizes,
record nesting, metadata allocations, geometry and timestamps are bounded.
Optional indexes are not followed; index-defined ordering and unqualified codecs
fail explicitly. The first video stream is selected while audio/other streams
are skipped. OpenDML AVIX sections and rec lists retain physical packet order.

Twelve independent FFmpeg sources match complete decoded YUV, timestamps and
durations, including audio-first stream numbering, fractional frame rates,
no-index files, nested records/odd padding and a split AVI/AVIX sequence. Another
36 complete output comparisons match CFR, preview frame selection and resized/
rotated preparation. Three sources pass native animated-preview and leased
H.264 encode/decode integration. Adversarial tests cover truncation, dimensions,
time bases, index ordering and excessive nesting. Fractional timestamps are
compared exactly as rationals rather than requiring identical tick numerators.
MJPEG, MPEG-4 Part 2, AVI H.264/HEVC and other unqualified variants remain gates;
this checkpoint does not imply support for every codec an AVI file can contain.

Full workspace: 388 tests pass, one explicit release-staging test ignored.
Strict all-target/all-feature Clippy, Rust 1.88 and headless checks pass.
No dependency changes were required for AVI; the preceding JPEG audit/notices
remain current. The installed production owner and user settings were untouched.

## Alpha7 isolated package checkpoint (2026-12-07 UTC)

The committed JPEG/AVI checkpoint 4ddd8dd passes all 388 tests from a clean Git
export locked/offline. Native alpha7 pinned to that commit also passes a clean
synchronized official core/extra Arch build, the same tests, both renderer gates,
empty-profile checks, extracted-runtime checks with an empty PATH and offline
release staging/rollback. The 10,241,591-byte payload has no Python or C codec
linkage; 335 notices plus a manifest are included. Pinned-SPDX namcap has no
error records; documented loader/dlopen and generated-GL source-path warnings
remain. See RUST_PACKAGE_QUALIFICATION.md for exact hashes/environment. The host
stable package/owner remain unchanged. Later grayscale changes are not in alpha7.

## Unsigned grayscale conversion checkpoint (2026-12-07 UTC)

Six independent opaque unsigned-16-bit PNG/TIFF sources demonstrated another
conversion mismatch: Pillow clips grayscale integer intensities to 255 for
render/upload conversion; Qt scales their full range for desktop previews.
The shared loader now exposes an explicit render conversion and leaves generic
preview decoding unchanged. Media preparation, positioned image output and
both Face image paths use the render conversion; desktop ImageSource retains
the original range scaling. This preserves the reference's distinct behaviors.

All six complete RGB/RGBA and stored thumbnail/JPEG outputs match Pillow; both
PNG previews match independent Qt 6.12.1 captures. Eighteen additional complete
Face canvases match through bundled/external/paste/composite paths. Other pixel
types retain their preceding conversion semantics. Signed/floating-point TIFF,
16-bit transparency and broader format/tag behavior remain qualification gates.
Cache revision 9 prevents reuse of images prepared before this correction.

Full workspace passes 391 tests (one explicit release-staging test ignored),
strict all-target/all-feature Clippy, Rust 1.88, headless and 34 exact default
render/mask comparisons. Dependencies/audit findings are unchanged. The alpha7
package qualifies its earlier JPEG/AVI commit and does not contain this change.

The grayscale checkpoint d5e8ea4 also passes all 391 tests from a separate clean
Git export locked/offline, including the explicitly tracked PNG fixtures.

## MJPEG qualification investigation (2026-12-07 UTC)

Nine independent FFmpeg AVI streams (54 frames) at 64x48, 96x80 and 66x50, each
in full-range 4:2:0/4:2:2/4:4:4, demonstrate why JPEG still-image qualification
cannot simply be reused as an MJPEG video guarantee. Neither libjpeg-turbo-rs
0.10.1 nor rusty_jpeg 0.5.2 matches the default FFmpeg raw planes on any complete
stream; the differences are one sample level. An isolated Rust coefficient/IDCT
prototype reproducing FFmpeg's simple integer transform matches all nine raw
streams exactly. The default FFmpeg output also matches its simple-IDCT option
on the initial source; this is distinct from Pillow's still-image target.

This is a private qualification prototype outside the app/source release, not
shipped MJPEG support. Required next work: pin upstream algorithm attribution
and notices, bound/qualify coefficient access and malformed input, preserve
full-range planes and sampling through rotation/resize, prove range conversion,
positioning and RGB preview against independent captures, then connect bounded
AVI/MJPEG decoding and run full regressions. An early 8-bit range conversion
would lose intermediate precision and must not be assumed equivalent. Existing
still-image decoding must retain its already qualified Pillow behavior.
Durable synthetic sources/oracles/probes are under the private qualification
workspace's 20261207/mjpeg directory; no user media is in that corpus.

## Native AVI MJPEG pipeline (2026-12-07 UTC)

The earlier MJPEG prototype is now integrated through bounded AVI packet decode,
preview, cache, ordinary H.264 preparation and positioned uploads. Eight-bit
single-scan baseline Huffman YCbCr 4:2:0/4:2:2/4:4:4 planes retain full range and
native component resolution until the final sampler. The separate video IDCT
matches FFmpeg; still JPEG rendering keeps its qualified Pillow implementation.
Header/table/packet/dimension/coefficient bounds and one-error iterator fusion
are enforced. Missing referenced quant tables cannot silently fall back to a
remaining table through the upstream coefficient API. True odd dimensions are
supported without indexing a floor-sized chroma buffer in previews.

Twelve synthetic AVI sources (72 frames), including 65x49 input, match complete
raw component captures. Another 48 complete resize and 72 CFR/position/rotation
outputs match independent FFmpeg captures. Nine additional comparisons verify
re-import, resize and positioning of native full-range AVC output. Six source
combinations pass animated/first preview, leased normal/positioned H.264 encode
and decode, range/phase metadata and failure-latching checks.

Independent verbose graphs establish different range behavior in the two legacy
upload paths: ordinary scale/yuv420p preserves JPEG full range; black-canvas
positioning converts foreground to limited range before composition. Native
preparation reproduces both. Normal H.264 output receives full-range/BT.470BG/
centered-chroma VUI in the native baseline SPS; FFprobe and FFmpeg independently
probe/decode nine native, cropped (94x62) and positioned outputs. Baseline VUI
inspection preserves range/phase when these outputs are re-imported. Range
conversion uses the n9.1 solver (master's later chroma-center solver differs),
on horizontal intermediates before vertical rounding. Existing limited-range
paths retain their preceding byte/pixel behavior. Cache revision 10 invalidates
older conversion semantics. This is not general color-metadata/profile parity.

All 398 workspace tests pass (one explicit release-staging check ignored),
strict Clippy, Rust 1.88, headless and 34 exact default renderer checks pass.
The isolated real-window capture of odd-size 4:2:2 MJPEG was inspected: video
preview and overlay controls are visible, background jobs are idle. Its missing
isolated service socket is expected and does not report production-owner state.
The native notice collector includes the pinned IDCT attribution/LGPL permission
in the lumi-image notice (335 files plus manifest). Dependency versions are
unchanged; fresh audit has zero known vulnerabilities and six unmaintained
warnings. The host installed package/owner/configuration were untouched.

Progressive/arithmetic/lossless/non-YCbCr/table-reuse JPEG video, MOV/MP4 MJPEG,
container-rotated JPEG, AVI MPEG-4 Part 2, exact RGB/Lanczos preview, broader color
profiles and native physical playback remain gates. Alpha7 predates this change.

## JPEG MOV/MP4, edits and rotation (2026-12-07 UTC)

The committed AVI checkpoint e5edf85 passes all 398 tests from a clean Git
export locked/offline. The next native path accepts QuickTime `jpeg` and MP4
`mp4v` only when a bounded esds parser identifies ISO/IEC 10918-1 object type
0x6c. MPEG-4 Part 2's 0x20 is rejected explicitly; descriptor lengths, nesting
counts, stream type and external table declarations are checked before decoding.

Fifty-five independent MOV/MP4 sources pass 220 complete raw/timing/preparation
comparisons. Coverage includes true 90/180/270 display matrices, odd dimensions,
VFR, trimmed intra-only edits, leading gaps, audio-first tracks and a larger
3072x1536 rotated 4:2:2 frame. JPEG-only edit alignment discards preroll and
aligns the first retained picture to the leading-edit delay. The native frame
iterator enforces increasing visible PTS and positive durations. Existing
non-JPEG edit handling retains its preceding behavior.

Quarter-turn 4:2:2 follows the reference's intermediate 4:4:4 expansion before
rotation. Expansion uses bounded tiles; unchanged JPEG planes move directly
without identity filtering/copying. Reference capture follows the actual explicit
scale filters; the earlier no-filter probe negotiated a different transpose
input format and was not valid evidence for the application workflow. The large
case's tiny target requiring an unqualified cascade is asserted to return one
error and fuse. New JPEG range-conversion paths fail closed rather than use the
legacy approximate fallback without range conversion. Cache revision 11 excludes
older outputs, including earlier native metadata/range fallback semantics.

Eight representative movies pass first/animated preview and leased normal/
positioned H.264 encode/decode integration. All sources have independent
positioned libx264 metadata captures: pure 4:4:4 is tagged left, subsampled
sources center (also after container rotation). Native baseline VUI now preserves
this distinction and explicitly retains left/center through re-import; normal
JPEG uploads preserve full-range/BT.470BG/center. Independent FFprobe/FFmpeg checks
also verify normal, cropped and positioned native files. This does not establish
general color metadata, all profiles or exact RGB preview equivalence.

A real-window capture of rotated odd-size JPEG MP4 was inspected. The first
capture raced a later busy repaint; qualification now waits for several idle
paints and rejects GPU readback if work resumed. The second capture shows active
controls, the rotated preview and overlays. This harness-only change is excluded
from normal builds; its missing isolated service socket is expected. Production
owner, host package and personal configuration remain unchanged. Alpha7 predates
these changes. Remaining media, desktop, install/upgrade, physical and final
Python-source-removal gates stay open.

The MOV/MP4 checkpoint passes 403 workspace tests (one explicit release-staging
check ignored), strict all-target/all-feature Clippy, Rust 1.88, headless and 34
exact default renderer checks. No dependency versions changed. The native
positioned 4:2:0/4:2:2/4:4:4 metadata is independently compared with reference
libx264 outputs; all checked range, matrix, chroma, dimensions and frame-count
fields match. Fifty-five positioned reference metadata records are pinned with
the corpus, and eight native encode/decode integration cases use those records.
