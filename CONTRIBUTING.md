# Contributing to Lumi

This community fork welcomes bug reports, fixes, documentation, face ideas,
and hardware testing. Stability and reliable installation come first. See the
[roadmap](docs/ROADMAP.md) for the current sequence of work.

## Development setup

This branch is the Rust port in progress; see [port status](docs/RUST_PORT_STATUS.md).
Use Rust 1.88 or newer, FreeType/Harfbuzz development packages and pkg-config.
Development checks do not require root or a panel:

```bash
cargo test --workspace --all-features --locked
cargo run --locked -p lumi-build-tools -- check
cargo run --locked -p lumi-build-tools -- catalog --check
cargo run --locked -p lumi-app -- artifact-info
```

Use isolated profiles for application/installer tests. Keep the stable installed
Python release as the production panel owner until native parity and hardware
qualification pass. Historical Python qualification lives in the stable source
revision; the native CI jobs compile/test Rust and compare recorded rendering
fixtures without a Python interpreter. See the [release checklist](docs/RELEASING.md)
for artifact, installation and physical gates.

## Making a change

Open an issue for substantial architecture or protocol changes before building
them. Small fixes can go straight to a PR. Describe the observable problem,
resulting behavior, and validation. Keep changes focused and add regression
coverage for bugs and failure recovery. Do not require hardware for ordinary
unit tests.

Protocol changes must identify the tested panel and firmware. Preserve known
working timing until physical tests establish a reliable replacement. Serial
ACKs alone do not establish that the panel displayed the intended result.
Avoid changing unrelated device state during diagnosis or discovery.

Use simulated sensor readings for screenshots. Report whether a result was
tested in a simulator, on a physical panel, or both. See
[compatibility](docs/COMPATIBILITY.md) and the [release checklist](docs/RELEASING.md).

## Reports and ideas

For bugs, include a version/commit, reproduction steps, environment, and
`lumi doctor --json` output. Review diagnostics and logs for personal paths
before posting them. A missing device or inactive optional daemon is a warning,
not proof of a broken installation.

Face ideas should describe the intended appearance, sensor needs, and panel
size. The [Faces guide](docs/FACES.md) describes the portable JSON format and
local gallery and visual editor. For curated catalog contributions, follow
[community/README.md](community/README.md), export a `.lumiface` bundle, and run
the catalog generator/check before submitting. Include attribution/license
metadata and test imports with both
frequency units and unavailable sensors. Existing custom overlay JSON remains supported.

Maintainers should acknowledge reports, explain decisions, and keep the roadmap
current. Contributions are reviewed for correctness, compatibility, and upkeep;
acceptance is not automatic. Additional maintainers and hardware testers are
welcome. Preserve existing attribution and GPL-3.0-or-later notices, including
the vendored transport's upstream credits.

### Static correctness and security checks

Run `cargo run --locked -p lumi-build-tools -- check` for formatting and strict
workspace Clippy, and `cargo test --workspace --all-features --locked` for
regressions. Investigate findings rather than suppressing a whole rule. Native
CI repeats these checks on stable Rust and tests the 1.88 minimum toolchain.
The native source audit deliberately fails while reference Python files remain;
that final removal gate must pass before native publication.

Theme contributions should include attributed assets, a deterministic generator
where appropriate, and fit the mask budget across the bundled fonts and time/unit
options. Gallery categories derive from expanded sensor roles and builtin/user
origin. Search/filter changes must not apply a Face or rebuild thumbnails.
