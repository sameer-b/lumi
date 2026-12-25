# Release checklist

Do not mark hardware checks complete based only on logs or mocked tests.
Keep the original author and vendored transport attribution intact.

## Rust port development tools

The `port/full-rust` branch is not yet qualified for production replacement.
Its native tools run without a Python interpreter:

```
cargo run --locked -p lumi-build-tools -- source-audit --root .
cargo run --locked -p lumi-build-tools -- check
cargo run --locked -p lumi-build-tools -- catalog --check
cargo run --locked -p lumi-build-tools -- preview-manifest \
  --version 0.3.0-alpha.1 --commit EXACT_40_CHARACTER_COMMIT \
  --checks-url https://github.com/sameer-b/lumi/actions/runs/RUN_ID \
  --output /new/evidence-directory /path/to/native-artifact.tar.gz
```

Source audit currently fails because the reference application and remaining
Python tools/tests are still tracked. Build products and Git internals are
excluded; symlinks are rejected rather than followed. Run the same audit on a
clean source export before claiming source removal is complete.

Preview manifests require a numbered SemVer alpha/beta/rc version, exact commit,
HTTPS evidence URL and nonempty regular artifact files with unique safe names.
They stream SHA-256 checksums, record byte lengths and keep physical validation
marked pending. Use a new output directory; existing evidence is never replaced.
This command only records artifacts: archive content, dependency/license audit,
runtime/version agreement, installed-build checks and hardware qualification
remain separate mandatory gates. It does not publish anything. The native assembler below adds archive-content, source-purity, embedded-resource
and executable/version gates; it does not establish full functional parity.

The source bootstrap now calls the Rust installer through Cargo, or through an
absolute executable supplied in `LUMI_NATIVE_RELEASE`. Installation performs
native staging and verification before activation. Test only isolated profiles
until the port's migration and physical qualification gates pass; keep package
manager installations managed by their package manager.

Native private removal is available through `lumi uninstall` or `./uninstall.sh`.
It stops an identified unit or manual owner and removes private code, launchers
and the managed unit while keeping settings, Faces and media. `--purge` deletes
the personal config/data; two empty coordination lock files remain. Source udev
cleanup targets only recognized rules in `99-lumi.rules`; `--keep-udev` retains
them. Use `--keep-linger` to retain user linger without a question, or
`--disable-linger` to explicitly disable it. Interactive use otherwise retains
the previous linger question; noninteractive use leaves it enabled. Privilege
prompts finish before the owner stops. Stop/setup failures retain application
files; an owner already stopped before a setup failure may need restarting.
An installed native executable with uninstall support can remove itself without
Cargo or Python. Release bundles use their adjacent `bin/lumi`; legacy Python
launchers are not automatically executed. Pacman installations use pacman.

## Automated checks

- [ ] CI is green for the exact release commit, including required GUI jobs.
- [ ] Build native binary and exact committed-source archives; extract outside the checkout.
- [ ] Run native tests from the source archive and lifecycle tests against its binary archive.
- [ ] Run `lumi doctor --desktop --no-device` with an isolated profile and no Python
  on PATH. Verify package integrity/ownership and package-managed refusal of private mutation.
- [ ] Validate installer syntax and test missing prerequisites before install mutation.
- [ ] Verify release metadata, license, assets, docs, and installer files in artifacts.
- [ ] Test existing configuration loading and document any migrations.

## Clean-system and hardware checks

- [ ] Record distribution, Rust toolchain, desktop, panel, firmware, and release commit.
- [ ] Install on a clean supported system using the documented steps.
- [ ] Launch Lumi from GNOME/KDE menus, verify taskbar grouping/icon, complete
  Setup, and confirm later launches open Faces. Check missing-tool and USB-permission
  remedies, report copying, and the launcher after upgrade/rollback/uninstall.
- [ ] Exercise missing ffmpeg/encoder, permission errors, and absent hardware.
- [ ] Upgrade an existing installation and verify settings/media survive.
- [ ] Validate upgrade, automatic restoration after failed startup, explicit rollback, and interrupted-activation recovery.
- [ ] Check user service startup belongs to the selected environment and process.
- [ ] Test stored image/video playback, brightness, and overlay enable/disable.
- [ ] Apply changes while video plays; visually verify the output.
- [ ] Apply all built-in and imported Faces, both frequency units, and accent changes;
  verify sample previews, missing-sensor placeholders, and media continuity.
- [ ] Rapidly select Faces during a transfer; verify the newest pending choice wins.
- [ ] Restore a saved Face after restart, offline selection, and interrupted USB transfer.
- [ ] Test GUI open/close with the daemon enabled and record interruption duration.
- [ ] Test cold boot, suspend/resume and shutdown. Deliberate unplug/replug
  testing is deferred under the [current scope](HARDWARE_VALIDATION.md#current-scope).
- [ ] Run an overnight soak; record resource use, transfer failures, and recoveries.
- [ ] Capture `lumi perf --json` before/after the soak, and compare identical
  offline benchmark commands before/after performance changes. Record the exact
  commit, Face/settings, dependency versions, fonts, and hardware/firmware.
- [ ] Test uninstall with settings preserved; test purge separately.

## Publication

- [ ] Resolve release blockers and document remaining limitations.
- [ ] Update changelog and compatibility evidence; synchronize package/runtime versions.
- [ ] Tag the reviewed commit and attach built artifacts and checksums.
- [ ] Verify the published download installs using the user-facing instructions.
- [ ] Announce the release with a link to reporting and contribution instructions.

## Deterministic Face capture

The Rust port replaces `tools/capture_face_frames.py` with:

```sh
cargo run --release --locked -p lumi-app -- capture-face-frames /new/frames.json
```

This captures every embedded Face/font combination across MHz/GHz, 12h/24h,
clock boundaries, extreme readings and missing sensors. The JSON object maps
`builtin:ID/font/unit/clock/sample` to RGBA and combined color/mask SHA-256
hashes, matching the historical Python capture structure. Use a new filename;
existing files and dangling links are refused. The completed output is private
(mode 0600) and appears only after all cases succeed. No panel, user library,
real sensors or external commands are used. Compare parsed JSON objects rather
than serialized bytes: whitespace differs from the historical Python tool.
Keep the independent recorded reference fixture unchanged when testing a port.
The existing `compare_font_variants` example remains the strict reference gate.

## Synthetic text-cache benchmark

The three historical Python benchmark workloads now run natively:

```sh
cargo run --release --locked -p lumi-app -- benchmark-text-cache pulse-static /new/static.json
cargo run --release --locked -p lumi-app -- benchmark-text-cache pulse-changing /new/changing.json
cargo run --release --locked -p lumi-app -- benchmark-text-cache telemetry-changing /new/telemetry.json
```

Each runs exactly 240 ticks without sleeping or contacting hardware/sensors.
The initial sample is primed before the first rendered tick, matching the
reference. Reports retain case, sent-frame count, complete color/mask sequence
hash, process usage and stage timings, plus native cache occupancy/reuse/eviction
counts and limits. Cache internals differ from the Python static-layout cache;
compare output hashes and bounded memory rather than expecting identical cache
counts. Stage `overlay.render` measures the native full tick and synthetic sink,
so its duration is not interchangeable with the narrower Python stage of the
same name. Static samples retain the five periodic safety sends.

Run the workloads sequentially with identical Face/font sources and workloads
when comparing performance. Telemetry intentionally preserves system-font
fallback; its report records the chosen default-font SHA-256. Portable regression
fixtures pin the existing licensed DejaVuSans test font and retain the reference
tool/commit/font hashes. Bundled RGB Pulse fonts stay embedded. Existing output
files/links are refused and successful reports are private (0600). These are
synthetic renderer measurements, not physical USB, daemon-idle, kernel-wakeup,
wall-power or overnight-memory measurements.

## Automated native preview publication

The tag workflow now builds the native desktop executable and runs its isolated
install/upgrade/rollback/uninstall tests. It then invokes the Rust assembler:

```sh
cargo build --release --locked -p lumi-app
cargo metadata --locked --offline --format-version 1 > /tmp/native-metadata.json
cargo tree --locked --offline -p lumi-app --edges normal,build --prefix none --format '{p}' > /tmp/native-tree.txt
cargo run --locked --offline -p lumi-build-tools -- prepare-release \
  --root . --binary target/release/lumi-rust \
  --metadata /tmp/native-metadata.json --tree /tmp/native-tree.txt \
  --tag v0.3.0-alpha.1 --commit EXACT_40_CHARACTER_COMMIT \
  --checks-url https://github.com/sameer-b/lumi/actions/runs/RUN_ID --output dist
```

Before building, set `LUMI_BUILD_COMMIT` to `git rev-parse HEAD`; the workflow
records the checked-out commit, including when the trigger uses an annotated
tag. The numbered preview tag must match the Cargo application version. The
assembler requires that exact clean Git checkout, rejects tracked Python
sources, packaging metadata and interpreter launchers, and exports raw Git
blobs. Git export-ignore/export-subst attributes cannot omit or rewrite source.
Symlinks/submodules and unsafe paths fail closed; untracked files never ship.

The assembler executes a private snapshot of the supplied binary with an empty
profile and no commands on PATH. `artifact-info` must report an optimized Linux
desktop/community build, matching version/source stamp and ELF architecture.
Every embedded face, artwork, font, full font notice and community bundle must
match the exact committed resource inventory. The source stamp is a build-time
declaration, not independent proof of reproducible executable bytes.

Both archives contain one versioned root directory. Binary bundles include
bootstrap installers, service/rules, release notes, build inventory, dependency
notices and complete curated-font licenses. Source archives include every
tracked regular file. Headers/order are deterministic for identical inputs;
this does not claim reproducible compiler output. SHA256SUMS and PROVENANCE.json
record archive bytes and the evidence URL. Existing output directories are
never replaced; inspect an explicitly reported partial-output failure before
retrying. The command does not publish or access a panel.

**Publication remains gated:** this development branch still contains Python
reference sources and its application version is not a numbered preview. The
assembler intentionally refuses it. Full behavior parity, native physical
qualification and the tracked external CI limitation remain open. Do not tag or
publish a mixed-source candidate, and do not replace the stable installation.
Before final cutover, update the protected branch's required check contexts to
the native CI jobs; the old Python job names are no longer produced here.
After publication, independently verify archive hashes and repeat the isolated
installed-artifact lifecycle and supported-system/hardware checklist above.
