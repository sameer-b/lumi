# Changelog

## Unreleased — community fork baseline

- Configurable CPU/GPU sensor overlays, persisted styling, and sensor discovery.
- Fastest-core automatic CPU frequency and selectable MHz/GHz display.
- Bounded serial transfers, exclusive access, and scoped USB recovery.
- Read-only `lumi doctor` diagnostics, including JSON reports and desktop checks.
- Installation prerequisites checked before modifying the app installation.
- CLI propagates command return codes, including GUI startup failures.
- Automated package/desktop checks, contributor guidance, and a release checklist.

Known limitations: full overlay refreshes take roughly ten seconds on the tested
panel; opening/closing the GUI transfers ownership to/from the daemon and can
interrupt overlays. Other panel sizes and firmware remain experimental.
