# Faces: choose, customize, and share

Open `lumi gui` and choose the **Faces** tab. Click **Minimal Clock**,
**Telemetry**, or **Compact Stats** to apply it over the current media. Accent
color and CPU frequency unit changes update the sample preview immediately and
queue a new application. The sample readings are illustrative, not live sensors.
The gallery currently targets the 2.1-inch round 480 × 480 panel.

![Faces gallery with sample readings](face-gallery.png)

Media continues playing underneath. The serial transfer still takes roughly
ten seconds on the previously tested panel. You can keep browsing while a
transfer runs; only the latest pending GUI choice is sent afterward. Accepted
transfers finish even if you close the GUI. The new gallery has automated,
simulated coverage; physical-panel validation remains on the release checklist.

Use **Import face…** to add a JSON file or `.lumiface` bundle, then click its tile to apply it.
**Export selected face…** includes the selected accent, unit, and sensor mappings
as its defaults. Imports do not automatically apply. Built-in and imported IDs
use separate namespaces; an import cannot replace a built-in. An identical
re-import is allowed, but different content with an existing imported ID is
refused. Change its `id` to keep both versions.

**Duplicate…** makes an imported copy with a unique ID, preserving attribution,
license, and your selected styling. It does not apply the copy until you choose
it. **Reset selected styling** restores that definition's accent, unit, and
source defaults through the service. **Restore default face** selects and
applies the bundled Minimal Clock with its defaults. Other Faces and settings
are retained. Imports/duplicates hold a library lock while choosing IDs and
writing files, so simultaneous copies cannot replace each other.

Gallery thumbnails/sample previews use a content-keyed memory cache limited to
64 entries and 8 MiB. Changes to definitions, options, or preview size invalidate
the key. Callers receive independent images, so editing one cannot damage a
cached preview. Hidden native previews retain their existing pause behavior.

The CLI supports the same workflow:

```bash
lumi face list
lumi face apply builtin:telemetry --unit GHz --accent '#73D7AA'
lumi face export builtin:telemetry telemetry.json --unit MHz
lumi face import telemetry.json
lumi face apply user:telemetry
lumi face duplicate builtin:telemetry --name "My telemetry"
lumi face reset builtin:telemetry
lumi face defaults
```

List/import/export do not start the device service. Application uses its shared
queue. Offline choices are saved for the next connection, including when the
panel was deliberately powered off; selecting a face does not wake it.

## Author a face

Start by exporting a built-in and changing its ID/name. A minimal complete face:

```json
{
  "schema_version": 1,
  "id": "my-clock",
  "name": "My Clock",
  "description": "A readable clock over my video.",
  "author": "Your name",
  "license": "GPL-3.0-or-later",
  "version": "1.0",
  "panel": {"width": 480, "height": 480, "shape": "round"},
  "defaults": {"accent": "#6FD8FF", "frequency_unit": "GHz"},
  "layout": {
    "interval": 2,
    "widgets": [
      {"type": "text", "data": "clock.time", "pos": [240, 240],
       "size": 72, "color": "$accent", "plate": true}
    ]
  }
}
```

Schema 1 accepts text, bars, and solid plates. Coordinates use panel pixels;
text positions default to the center anchor. Text uses installed fallback fonts.
Schemas 2 and 3 add bundled static images and fonts (see below). Videos, scripts,
and remote assets are not accepted in Face definitions. Use the Media tab for the underlying image/video.

| Widget | Fields |
| --- | --- |
| `text` | `pos: [x,y]`, either `text` or `data`, optional `size` (8–96), `color`, `anchor`, `format`, `placeholder`, `plate` |
| `bar` | `rect: [x,y,width,height]`, `data` (`cpu.load` or `mem.load`), optional `fg`, `bg`, `radius` |
| `plate` | `rect: [x,y,width,height]`, optional `color`, `alpha` (0–255), `radius` |

Colors are `#RRGGBB` or `$accent`. Text `plate` is a boolean or an object with
`color`, `alpha`, `pad` (0–20), and `radius` (0–30). Numeric text formats accept
`{value}`, `{unit}`, `{rate}`, and CPU-specific `{frequency}`; precision can be
`.0f` through `.3f`. For example, `CPU {frequency}` follows the MHz/GHz choice (one decimal in GHz, whole MHz),
while `CPU {value:.0f}{unit}` shows a temperature. Clocks arrive preformatted.
Static text uses `text`, without `data` or `format`.

Supported roles: `clock.time`, `clock.date`, `cpu.freq`, `cpu.temp`, `gpu.temp`,
`cpu.load`, `mem.load`, and `mem.used`. Missing readings show a placeholder
(`--` by default). Only providers needed by the active layout are polled.
Optional source mappings go under `defaults.sources`, for example
`{"cpu.freq": "cpu.freq.core0"}`. Use **Overlay → Refresh available sensors**
to discover channel IDs on your machine. If a mapped channel disappears, the
automatic role is used when available. Portable faces should prefer automatic
roles over machine-specific channel IDs.

JSON manifests are limited to 256 KiB and 32 widgets, with a 2–60 second scheduling interval.
Physical transfer time determines the actual refresh rate. Imports are rendered
with normal and extreme sample readings to check the panel's mask budget;
opaque text backings usually reduce fragmentation. Every changed live face frame
is also checked. An over-budget frame is skipped, retaining the previous frame,
with a warning in the service log. Transparency on the panel uses a binary mask,
so partial alpha can look different from the local preview.

## Saved state and recovery

Imports live in `~/.config/lumi/faces/`. The current definition is also snapshotted
in `~/.config/lumi/overlay.json`, together with its options; deleting or modifying
an imported file does not alter a running face or prevent its restoration after
restart. Click its tile again to apply an edited definition. Per-face local
overrides are stored separately under `face_options`; exporting turns your chosen
options into portable defaults.

A candidate is validated and rendered before sending. The service saves its
selection after sending successfully. Non-transport failures attempt to restore
the previous overlay and saved configuration; recovery failures are reported.
Serial failures retain the saved selection and use normal reconnect recovery.
No device protocol can promise an atomic visible switch after a partial USB
write. See [settings recovery](SETTINGS.md) and [the control API](CONTROL_API.md).

The Overlay tab still offers the earlier sensor editor and custom layouts.
The visual editor and curated community browser extend the same declarative
format and single-owner application flow.

## Portable image and font bundles

Schema 1 remains supported. Schema 2 adds `assets`, a map of IDs to metadata:

```json
"assets": {
  "logo": {
    "path": "assets/logo.png", "kind": "image",
    "sha256": "<64 lowercase hexadecimal digits>", "bytes": 1234,
    "author": "Artist", "license": "CC0-1.0", "notice": "Optional attribution"
  }
}
```

The manifest entry's bytes and checksum must match the actual file. Image widgets
use `{"type":"image","asset":"logo","pos":[240,240],"size":[64,64]}`;
anchors are `center` or `nw`. Text widgets may set `"font":"font-id"` for
a declared font asset. No paths from widgets are accepted. An opaque 480×480
image can supply a background; underlying device video remains in the Media tab.

A `.lumiface` is a plain ZIP with `face.json`, the exact declared
`assets/ID.extension` files, and an optional regenerated `preview.png`. Each asset
requires author/license metadata; export preserves notices. Only bundle assets
you have permission to redistribute. Bundles have at most 16 assets and 32 MiB
of file/uncompressed content. Images support static PNG/JPEG/WebP, at most
16 MiB, 4096 pixels per dimension and four million pixels. Fonts support
TTF/OTF at most 2 MiB. Manifests have at most 32 widgets.

Imports reject traversal, unknown/duplicate members, symlinks, encryption,
ZIP64, ZIP comments, oversized directories and checksum mismatches. Native
decoding runs in a separate worker with a ten-second timeout, four CPU seconds
and a 512 MiB address-space limit. These resource limits contain accidental
resource exhaustion; they are not an operating-system security sandbox. The
staged rendered layout must pass its mask budget before persistent publication.

Assets live by SHA-256 under `~/.local/share/lumi/face-assets/`, independently
of the original download. Imports are explicit permanent library additions;
they are not conversion-cache entries and `lumi cache clear` retains them.
Export asset-bearing Faces as `.lumiface`; JSON alone cannot carry their files.
Asset-free Faces can use either format. Missing/changed assets produce a useful
error; reimport the original bundle to repair them. Gallery errors are isolated
to the affected Face. Rendering failures keep the last working physical frame,
and saved resources are checked before opening the panel.

## Reusable design elements (schema 3)

Schema 3 retains assets and adds three optional maps. `palette` holds up to 16
named `#RRGGBB` colors, referenced by widget color fields as `$palette.name`.
`variables` holds up to 16 printable strings (80 characters) or finite numbers
with absolute value at most one million. A whole widget value can reference
`$variable.name`; static text can insert `${name}`. Substitution is one pass,
with no expressions, scripts, recursive interpolation, or attribute access.
Resolved fields still pass the normal widget validation.

`groups` holds up to eight named lists of 1–32 widgets. Place a reusable group
with `{"type":"group","group":"heading","offset":[20,10]}`. Offsets shift
member `pos` or `rect` coordinates; final coordinates must remain valid. Groups
cannot contain other groups. The expanded layout still has at most 32 widgets,
and unused group definitions are validated too. Names use lowercase letters,
digits and hyphens, begin with a letter, and have at most 32 characters.
Definitions retain their authoring maps when saved/exported.

## Visual editor

Select a Face and choose **Edit face…**. Drag its square anchors to position
layers; **Snap** sets movement spacing in panel pixels. The faint guide lines
are 40 pixels apart. Select layers to edit their readings, text, dimensions,
font size, color, or bundled font through the form, then **Update layer**.
Numeric fields also accept `$variable.name`; text accepts `${name}`; colors
accept `$accent` or `$palette.name`. A drag replaces coordinate variables with
explicit snapped coordinates. Image layers already in a bundle can be resized
and positioned; attach original image/font files when authoring the bundle.

Add text, bars, or plates. **Earlier/Later** changes drawing order. Select adjacent
layers with Shift/Ctrl and **Make group…** to store a reusable group. Insert
another instance with **Insert group…**; dragging its handle changes its offset.
**Expand group** makes concrete independent layers. This resolves palette and
variable references in that instance. Other instances keep their references.

**Edit palette…** and **Edit variables…** manage up to 16 entries each. Double-click
a palette value to open its color picker. References must remain valid: removing
a referenced entry is rejected. Undo/redo keeps at most 50 prior versions and
8 MiB of serialized history. Invalid edits are rejected as a whole.

**Save** updates a user-created Face in place; **Save and apply** also queues it
through the normal single-owner service. **Save a copy** keeps a separate version.
Built-ins offer **Save copy** and **Save copy and apply** once; edit that saved user
Face afterward to update it in place. Saves check render/mask limits and preserve
attribution/assets. The editor never opens the device, and Save alone leaves the
active panel snapshot unchanged. Closing without saving discards the draft.

## Community gallery

**Community faces…** explicitly opens the network catalog in a background
worker. Choose a name to generate a validated sample preview. **Import** adds
a local Face; **Import and apply** additionally queues it through the service.
There is no network request when opening the normal local gallery. Failed
downloads do not affect the active Face. The last validated index and up to
16/64 MiB of downloaded bundles are cached for offline browsing; imported Faces
remain available independently. See [community contribution instructions](../community/README.md)
for adding your own Faces, licensing, immutable revision checks and cache limits.

## Text background color and opacity

On the Faces tab, choose **Background → Customize…**. Enable **Customize readout
backings** to choose background color and opacity (0–100%). These settings apply
**behind text only**. Text stays opaque, the author's padding/radius are retained,
and the area outside text backings stays transparent. Disable custom backings
to restore the widgets' own styling. There is no full-panel tint control.

Preview changes locally; **Apply** queues one validated change, while **Cancel**
keeps your current choice. The editor's **Background…** button uses the same
dialog and undo history. The panel uses a binary visibility mask, so partial
opacity behind text may appear solid over video and differ from the sample.

```bash
lumi face apply builtin:telemetry --backing-color '#613583' --backing-opacity 70
lumi face apply builtin:telemetry --face-backings
lumi face export builtin:telemetry styled.lumiface --backing-color '#142030' --backing-opacity 100
```

Styling is saved per Face, survives restart, and is included in duplicates and
exports. **Reset selected styling** restores its defaults. Schema 4 supports
`backing_enabled` (boolean), `backing_color` (`#RRGGBB`), and `backing_opacity`
(integer 0–100). Old rc3 full-panel color/opacity fields are accepted only for
migration: a previously enabled full tint becomes a text backing if explicit
custom text styling was not already enabled. The retired fields are dropped
from normalized options and exports; they never generate a full-panel layer.
Old full-panel CLI flags have been removed. Authored Face artwork/plate widgets
are independent of this text styling control.

Active styled snapshots use schema 4 to guard older releases from overwriting
newer data. Before downgrading to a release without schema 4, select
`lumi face defaults` in the newer version or restore a compatible config backup.
The Overlay tab's earlier sensor editor retains its per-readout background fields.

## Pick a font

Choose **Default font** on the Faces tab. Search by family name or filter
Monospace, Sans, Display, or fonts already bundled with the Face. Every list
entry shows sample digits, and the large preview renders your actual Face at
its authored text sizes. **Apply** queues one change; **Cancel** leaves it alone.
Choose **Face default** to restore the Face's own font choices.

Twelve open-source families are bundled offline: Inter, Roboto, Open Sans,
Atkinson Hyperlegible, JetBrains Mono, Roboto Mono, Fira Code, IBM Plex Mono,
Source Code Pro, Space Grotesk, Orbitron, and Oxanium. Monospaced families are
useful for stable-width sensor digits. See [font credits and licenses](FONT_CREDITS.md).

In the visual editor, **Default font…** changes the Face-wide fallback. Select
a text layer and use its **Font** button for a different family on that layer.
Individual layer fonts take priority over the default. Font size remains in
the layer's Font pixels field. Choices participate in undo/redo and save-copy.

Accepted packaged-font choices are copied into the content-addressed asset store
so active snapshots survive catalog upgrades. Exports include the actual font
bytes and complete OFL notice, preserving the Regular variable-font instance.
Schema 5 adds `defaults.font_family` (`face`, `builtin:ID`, or `asset:ID`) and
`font_style` (`file-default` or `Regular`). A text layer may set `font_style`
alongside its `font` asset reference. Portable exports replace builtin selectors
with bundled asset references; older releases reject newer snapshots without
overwriting them. Select a compatible default Face before downgrading.

```bash
lumi fonts
lumi face apply builtin:telemetry --font builtin:jetbrainsmono
lumi face export builtin:telemetry readable.lumiface --font builtin:inter
```

### Time format

The **Time format** picker offers **12-hour · 2:35 PM** and **24-hour · 14:35**.
AM/PM follows the system clock automatically, including midnight (12:00 AM) and
noon (12:00 PM). Clock text scales down to fit its original 24-hour width when
needed, preserving existing card layouts. Faces without clocks disable this
picker in the gallery. Existing Faces keep 24-hour time until changed.

The editor offers the same picker with undo/redo. Shared copies and active
snapshots retain the preference. Schema 6 adds optional `time_format` defaults
(`12h` or `24h`); schemas 1–5 remain supported. Older Lumi releases reject a newer
snapshot without replacing it as corrupt; reset to a default Face before
downgrading. CLI example: `lumi face apply builtin:rgb-spectrum --time-format 12h`.
This setting changes Face clocks; the legacy standalone clock layout and date
format are unchanged.

### Saving and application feedback

When editing a user-created Face, **Save** and **Save and apply** retain its ID
and replace its existing file atomically. The name can change without creating
another entry. **Save a copy** creates a separate variation. Built-ins remain
package-owned: create a copy once, then edit that user Face in place. If another
editor changes the file, or the original is moved/deleted, saving reports the
conflict and keeps your draft; reopen the Face or save a copy. No overwrite
confirmation is needed for the explicitly selected user Face.

Edited defaults replace that Face's old gallery styling preferences. Save alone
retains the active panel snapshot; Save and apply uses the updated defaults and
existing selection queue. Other Faces' preferences are preserved.

A feedback banner at the top of the gallery shows **Queued**, **Applying**, and
elapsed time with an animated activity bar. The bar does not claim a percentage.
Browsing remains available; the latest pending selection wins. Completion shows
the Face name sent to the panel, or confirms that it was saved for a disconnected
panel. Errors stop the animation and offer **Retry**, which resubmits the exact
failed Face/settings even if you have browsed elsewhere. Old request completions
do not clear the newest request's progress. Timers stop when finished or closed.

### Individual backgrounds, borders and refresh delay

Open **Edit face**, select a text layer, and choose **Background and border…**.
Enable **Use individual styling** to give that clock/readout its own color,
opacity, padding, corner radius and border. **Show background** can disable only
that layer's backing. Turning individual styling off resumes shared styling.
The shared Background dialog optionally sets geometry/borders for layers without
individual overrides. Changes participate in undo/redo and Save / Save and apply.

Padding is measured from the text to the inside of the border. Border thickness
adds to the outer bounds. The preview and mask-budget validation catch oversized
styles before applying. Text/borders stay solid; the panel's binary visibility
mask limits blending of translucent fills over video.

**Refresh delay** offers Face default or 2–60 seconds in the gallery and editor.
It is the delay after a completed frame; transfer time is additional. Clock-only
Faces still wake at visible time boundaries. Explicit longer delays also reduce
native sensor polling; an open sensor preview temporarily polls more often.
`lumi face apply builtin:telemetry --interval 30` selects a 30-second delay;
`face export` accepts the same flag. Schema 7 adds optional `update_interval`,
shared `backing_shape_enabled`, `backing_padding`, `backing_radius`,
`backing_border_color`, `backing_border_width`; text `backing_override` and plate
`border_color`/`border_width`. Older versions reject schema 7 without overwriting
it. Existing definitions do not acquire new geometry unless requested.

The gallery's **Last applied** line persists the name and local date/time of the
last successful explicit face, overlay, image or video application. Offline
saves, clock ticks and reconnect restoration leave it unchanged. A successful
transfer confirms protocol completion, not independent visual verification.

### Finding Faces

The offline gallery includes sixteen built-ins; see [collections](FACE_COLLECTIONS.md).
Search matches names, descriptions and authors. Category filters select built-ins,
user Faces, clocks only or performance layouts. Filtering never applies a Face or
rebuilds thumbnails. Ctrl+F focuses search, Enter moves to results, and Enter on a
result applies it. Saving/importing an explicit selection reveals it by clearing
filters; Refresh gallery keeps your current search.

Application completion shows separate send/execution and queue durations when
supported by the owner. Compatibility timing is identified after transfers that
use the full firmware windows. Queue time can include an earlier background or
foreground operation; accepted serial work is never interrupted. Older owners
continue to show the existing completion message.

**Live sensor status…** opens read-only diagnostics for the selected Face's actual
sources. It distinguishes updated, delayed and missing/warming readings. Sample
Face previews remain synthetic, as labeled; the separate live window reads the
owner. Its polling stops when hidden or closed and temporarily requests faster
preview sensor sampling while visible.

### Favorites, local tags and keyboard editing

Use **Favorite** and **Tags…** beside the selected Face. Favorites and tag filters
combine with category/search; tag words are searchable. Tags are comma-separated,
case-insensitive, at most eight per Face and 24 characters each. Organization is
local to this desktop and does not alter exports, authored definitions or the
panel. Refresh preserves filters; explicit saves/imports reveal their selection.

Focus the editor canvas: **arrows** move selected layers one pixel;
**Shift+arrows** move by Snap spacing. **Ctrl+Up/Down** reorders the current layer
from canvas or layer list. **Ctrl+Z / Ctrl+Shift+Z** undo/redo in those views;
text fields keep normal text editing. Multi-layer movement is atomic and preserves
relative offsets; invalid boundary moves leave the entire selection unchanged.
