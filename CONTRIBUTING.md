# Contributing to Lumi

This community fork welcomes bug reports, fixes, documentation, face ideas,
and hardware testing. Stability and reliable installation come first. See the
[roadmap](docs/ROADMAP.md) for the current sequence of work.

## Development setup

Use an isolated environment; development does not require root or a panel:

```bash
python3 -m venv .venv
source .venv/bin/activate
python -m pip install -e '.[gui,sensors,test]'
QT_QPA_PLATFORM=offscreen python -m pytest -q
python -m lumi.cli doctor --desktop --no-device
```

Install your distribution's ffmpeg package for media conversion. Tests mock
USB and sensor tools. Core-only installations may skip optional GUI tests;
desktop CI jobs require Qt and run them. CI tests built wheels using the tests
shipped in the source archive, outside the checkout.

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

Install the pinned analysis extra (`python -m pip install -e '.[analysis]'`) and
run `python tools/static_audit.py`. This checks Python 3.9 parsing, selected Ruff
correctness rules and Bandit medium/high findings. Investigate findings rather
than suppressing a whole rule. The desktop CI job repeats the same check.

Theme contributions should include attributed assets, a deterministic generator
where appropriate, and fit the mask budget across the bundled fonts and time/unit
options. Gallery categories derive from expanded sensor roles and builtin/user
origin. Search/filter changes must not apply a Face or rebuild thumbnails.
