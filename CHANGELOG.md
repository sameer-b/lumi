# Changelog

## Unreleased — community fork baseline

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
