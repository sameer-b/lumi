# Cleanup, transfer diagnostics and organization — December 2026

## Shipped

[PR #44](https://github.com/sameer-b/lumi/pull/44) adds preview-first protected
installation cleanup and eight bounded completed-transfer diagnostics.
[PR #45](https://github.com/sameer-b/lumi/pull/45) adds local gallery favorites/tags
and scoped editor keyboard movement, ordering and undo/redo. Local organization
does not change authored/exported Faces or panel selections. Organization-save
errors retain the application progress banner.

The installed local preview is **0.2.0rc18**. All **112 runtime resources** match
the audited wheel. Current rc18, rollback rc17 and extra rc16 are retained; the
owner is ready with original media and Face active. Existing saved styling/media
remain. Reopen Lumi to load new controls; no old GUI draft was closed by this work.

## Installation cleanup evidence

An initial native cleanup removed 16 inactive environments; the final post-upgrade
cleanup removed one more. In total **17 environments** and **12.65 GiB of apparent
file size** were removed. `du -sh` for the versions directory changed from about
**14G to 2.3G**. Apparent file size and directory allocation are distinct from an
exact free-space measurement on a concurrently used filesystem.

A native older-interpreter trial with `--keep 0` confirmed its running environment
was protected, then terminated only that test child. Unit tests cover current,
rollback and extra retention, process references in argv/cwd/environment/maps,
processes detected before/after quarantine, uninspectable interpreters, unknown
paths, symlinks and pending activation recovery. Cleanup holds install/activation
locks, rescans processes and verifies each owned target; settings, media, assets
and caches are outside scope. Unknown/interrupted quarantine paths are preserved.
Manual launches of obsolete paths during removal remain outside managed activation.

## Slow-transfer investigation

A passive 120-second read-only observation collected nine performance snapshots.
The final eight completed transfers contained **6 known ACKs** and **2 missing ACKs**.
The missing cases received **zero bytes** throughout approximately 2.015 and
2.021 seconds of color-reply polling, with empty init/mask reply previews too.
Their complete transfer durations were **8.008 and 8.034 seconds**. The known ACKs
arrived at about 50 ms in the observed examples and completed after the existing
quiet guard. No late ACK was observed in those missing cases' recorded windows.

This narrows the slow path to an absent host-observed reply, rather than queue
wait or an observed late complete token. It does **not** establish whether firmware
or USB delivery loses the reply; a bus-level capture is still needed. ModemManager
was inactive and no brltty process was observed. A single owner retained the serial connection throughout the observation. No packet, read deadline, settle guard or fallback policy
was changed. Missing/unrecognized replies deliberately retain compatibility waits.
Recent diagnostics are bounded in memory and sanitized, not a persistent raw log.

## Regression and UI checks

- Rc17: **543 source tests** plus packaging skip, **544 artifact tests**; static
  correctness/security and packet-regression checks pass.
- Rc18: **555 final desktop wheel/source-archive tests**; core-only **498 passed,
  57 optional skips**. Static checks and focused schema-preservation tests pass. The final artifact
  suite includes every final test.
- Inspected gallery capture; installed offscreen UI verified favorite/tag
  persistence, zero panel requests from organization, and keyboard movement/undo.
- Keyboard tests keep text-field arrows separate, validate atomic multi-layer
  movement/rejection and preserve undo behavior. Favorite/tag filtering does not
  rebuild thumbnails or overwrite applying feedback.

Artifact tests run outside the checkout, including real isolated staged installs
and rollback. Native upgrades used the negotiated display-preserving handoff.
No independent physical visual/boot/suspend/unplug claim is added. GitHub dispatch
still returns HTTP 422 despite enabled repository settings (#27); local tests are
not fabricated hosted checks, and no official release is published.

Private evidence roots: `~/.local/state/lumi/validation/20261201-cleanup` and
`~/.local/state/lumi/validation/20261201-organization`. Exact-head merge audits
restore and compare full branch-protection settings after each authorized
exception. Physical qualification, hosted execution and bus-level ACK attribution
remain in the maintainer issue list.
