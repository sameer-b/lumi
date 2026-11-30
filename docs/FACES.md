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

Use **Import face…** to add a JSON file, then click its tile to apply it.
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
Images, videos, custom font files, scripts, remote assets, and archives are not
part of this schema. Use the Media tab for the underlying image/video.

| Widget | Fields |
| --- | --- |
| `text` | `pos: [x,y]`, either `text` or `data`, optional `size` (8–96), `color`, `anchor`, `format`, `placeholder`, `plate` |
| `bar` | `rect: [x,y,width,height]`, `data` (`cpu.load` or `mem.load`), optional `fg`, `bg`, `radius` |
| `plate` | `rect: [x,y,width,height]`, optional `color`, `alpha` (0–255), `radius` |

Colors are `#RRGGBB` or `$accent`. Text `plate` is a boolean or an object with
`color`, `alpha`, `pad` (0–20), and `radius` (0–30). Numeric text formats accept
`{value}`, `{unit}`, `{rate}`, and CPU-specific `{frequency}`; precision can be
`.0f` through `.3f`. For example, `CPU {frequency}` follows the MHz/GHz choice,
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

Files are limited to 64 KiB and 32 widgets, with a 2–60 second scheduling interval.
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
Community catalog downloads, bundled media assets, and a visual editor remain
on the [roadmap](ROADMAP.md).
