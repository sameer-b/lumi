# Settings durability and compatibility

Lumi stores settings under `~/.config/lumi/`. The settings store uses a unique
temporary file, flushes its contents, atomically replaces the selected file,
and flushes the parent directory. Read/modify/write operations hold a per-file
lock across processes. A reader sees a complete old or new file.
Settings symlinks are preserved; saves, locks, and backups use the resolved
target, including when settings are linked from a dotfiles directory.

| File | Format | Compatibility |
| --- | --- | --- |
| `overlay.json` | Object with `schema_version: 1` | Legacy `preset` remains an alias of `layout`; unknown extension fields are retained |
| `gui.json` | Object with `schema_version: 1` and `setup_seen` | Remembers that Setup was seen; unknown extension fields are retained |
| `state.json` | Playback object with `schema_version: 1`, or `null` when cleared | Older releases can still read kind/path/device name/rotation and the null tombstone |
| `brightness` | Plain integer | Retains the format used by older releases; values are bounded to 0–100 |
| `uploads.json` | List of device file names | Retains the format used by older releases; entries are validated and deduplicated |

Existing objects without a schema version are treated as legacy version 0 and
normalized in memory. The next explicit save writes version 1. Normal reads do
not rewrite existing files; an absent overlay file gets first-run defaults.
Unavailable custom layout IDs are kept, so a temporary missing layout does not
erase the user's choice. This does not make an unavailable layout renderable.

For each file, the store keeps at most one `.bak` copy and one `.corrupt` sample.
The backup is the prior validated contents (or the initial value on first save).
If a file becomes unreadable, a valid backup is used in memory. Without a valid
backup, defaults are used. The original file is left unchanged until an explicit
save, which preserves its bad bytes in `.corrupt`. Repeated identical read errors
are logged once until healthy reads resume, preventing preview polling from
filling logs. Unknown newer schemas in a primary or backup are refused rather
than silently overwritten.

Clearing playback writes a `null` tombstone to both copies; clearing upload
history writes `[]` to both. Recovery cannot resurrect deliberately cleared data
from an old backup. A missing playback file also stays cleared, matching older
releases that removed it. Disk errors are reported as settings errors and do not
trigger serial reconnection or USB recovery.

The GUI sends only edited readout fields. Locked updates merge those fields
with the current data, preserving unrelated layout/enable changes and other
clients' readout edits. Callers intentionally replacing an entire configuration
with `save_config` still replace its supplied document.

To investigate a failure, first keep copies of the primary, `.bak`, and `.corrupt`
files. Inspect which contains the intended settings before restoring it with the
app and service stopped. If a newer schema is reported, use the matching newer
Lumi version; downgrading application code does not downgrade configuration.

These guarantees apply to each settings file, not one transaction across device
commands and every file. Filesystems and hardware still need working durable
writes. No physical USB transfer timings are changed by the settings store.
