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
remain separate mandatory gates. It does not publish anything. The existing
Python release workflow below still needs replacement before native publication.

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
- [ ] Build both wheel and source archive; install the wheel outside the checkout.
- [ ] Run tests shipped in the source archive against that installed wheel.
- [ ] Run `lumi doctor --desktop --no-device`; use `python -m pip check` in
  private wheel environments and package integrity/ownership checks for native
  installations. Verify package-managed rollback refuses private mutation.
- [ ] Validate installer syntax and test missing prerequisites before install mutation.
- [ ] Verify release metadata, license, assets, docs, and installer files in artifacts.
- [ ] Test existing configuration loading and document any migrations.

## Clean-system and hardware checks

- [ ] Record distribution, Python, desktop, panel, firmware, and release commit.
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

## Automated preview publication

The tag workflow deliberately accepts numbered alpha/beta/rc previews only
until physical evidence is recorded. Synchronize `pyproject.toml` and
`lumi.__version__`, add `docs/releases/VERSION.md`, and update CHANGELOG.md.
Merge the audit PR through required checks. After master CI passes on that exact
commit, create/push `vVERSION` at the commit. The release workflow reruns the
three CI profiles on that tag, audits matching wheel/source contents, licenses,
assets and installer files, checks metadata with twine, emits checksums and
provenance, then creates a GitHub prerelease with those artifacts and notes.
A failing job prevents publication. This uses the workflow's scoped repository
token; there is no PyPI upload or external announcement.

After publication, download the attached source/wheel/checksums, verify hashes,
and rerun the installed-wheel/source-archive and isolated staged-install smoke
against the actual downloaded files. Record the exact workflow, commit and
results in the release evidence. Leave native/physical checklist entries open
until actual testing provides evidence.
