# Media and preview caching

CLI video/GIF preparation and GUI positioned image/video preparation use the
conversion cache under `~/.cache/lumi/conversions/v1/`. Identity includes the
source SHA-256, source format, recipe version, dimensions/geometry, and rotation.
Files with the same basename/mtime but different contents cannot collide.
Completed output hashes are verified before reuse. Source changes during a
conversion cause a retryable error instead of publishing a mismatched cache key.

The cache retains at most 128 outputs and 512 MiB of output bytes, evicting least
recently used entries. Small metadata files are additional. One active conversion
can temporarily coexist with retained outputs; its size and runtime are monitored
and it is cancelled above the output limit or after ten minutes. Encoders run
without interactive input or buffered logs. GIF input is read for one cycle;
the panel loops the resulting stored video.

Conversions are serialized under a cache lock, retained as a consumer lease
until the upload request finishes. Clear/prune operations wait for the lease.
The service separately pins accepted input descriptors, so client exit or atomic
source replacement cannot remove an accepted queued transfer's data. Failed or
interrupted conversion work is not published and abandoned temporary outputs
are cleaned on the next preparation. Public Python callers using a conversion
across I/O should use `media.prepared_video`/`prepared_positioned` as context
managers; `transcode_cached` returns an ordinary evictable cache path.

```bash
lumi cache status
lumi cache status --json
lumi cache clear
```

These commands do not start a service or touch the display. Clear removes only
recognized conversion outputs/metadata, preserving original files and the saved
media library under `~/.local/share/lumi/media/`. The old basename/mtime cache
files in that library are left intact; they are not trusted as new cache hits.

The owner also remembers at most 128 successful upload identities for its
current connection. Reapplying identical content/options reuses that stored
media; a cached no-play request preserves current playback. Explicit destination
names participate in identity. Replacing or deleting a destination invalidates
its old identities. Connection loss, shutdown, or a new owner clears all records;
reuse is never inferred across unknown device state. Failed cached playback
falls back to a fresh upload, while transport failures use normal recovery.

Gallery previews have a separate 64-entry/8 MiB memory cache keyed by definition,
options, and preview size. Returned images are independent. Sensor histories
remain limited to 120 readings per live channel. User-owned saved media is a
library, not regenerable cache data, and is never automatically pruned.

Each layout caches up to 64 cropped static text/plate tiles, charged against
512 KiB including a small metadata allowance. Cache identity includes widget
type/style, panel dimensions, and font context. Dynamic and unknown widget types
are rendered normally; oversized tiles are not cached. Tiles are composited in
the original order rather than flattened together, preserving alpha rounding.
The GUI retains at most four preview layouts with capacity reserved for each
layout's tile cache. No encoded overlay payload is retained between ticks.

The legacy image-widget decoder has a separate 32-entry/16 MiB pixel cache,
invalidated by file version and requested size. Sources are limited to 16 MiB,
4096 pixels per dimension, and four million pixels before conversion; requested
sizes have the same dimension/pixel limits. Invalid/oversized legacy icons are
omitted. Use prepared media for larger source material.
