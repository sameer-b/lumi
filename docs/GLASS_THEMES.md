# Glass themes

Three original Apple-inspired Faces ship in the offline gallery. Open **Faces**,
select a theme, then choose **Apply**. Your current media keeps playing. Each
Face uses bundled Inter Regular, with no system font installation or downloads.

![Glacier, Midnight and Orchid previews](glass-themes.png)

| Face | Colors and shapes | Readings |
| --- | --- | --- |
| Glass · Glacier | Pearl and icy blue, a large clock card, rounded performance dock | Time, date, fastest current CPU core, CPU/GPU temperature |
| Glass · Midnight | Deep navy, cyan, luminous rims and compact rounded tiles | Date, fastest current CPU core, CPU/GPU temperature |
| Glass · Orchid | Lavender and pearl, soft clock card and paired metric tiles | Time, date, CPU and memory utilization |

Choose **Default font** to try other bundled families. The accent selector changes
Midnight's main frequency value, Orchid's usage bars, and each theme's pill detail.
MHz/GHz works for frequency readouts. Duplicate a Face and open the visual editor
to move, resize, remove or replace layers. Card colors are original baked artwork;
changing the accent does not recolor those image layers. Text background settings
continue to apply behind text only.

The inspiration is Apple's material hierarchy, rounded surfaces and clear type:
[Apple's materials guidance](https://developer.apple.com/design/human-interface-guidelines/materials).
These are independent designs using open-source Inter, rather than Apple fonts,
icons, logos or system assets. Font licenses are in [FONT_CREDITS.md](FONT_CREDITS.md).
All card artwork is original Lumi work under GPL-3.0-or-later.

The hardware has a visibility mask, not a compositor that can blur or refract its
playing video. Glass is therefore simulated with pre-rendered gradients, specular
edges and soft tints. Card interiors are opaque, matching the gallery and physical
rendering; media remains visible outside the cards. There is no live blur or extra
animation loop. Small static artwork uses the existing bounded image cache and
normal two-second Face refresh interval. Normal/extreme readings in MHz/GHz and
all twelve catalog fonts are checked against the conservative panel mask budget.

Exports include the card images, font bytes and complete notices. Accepted active
snapshots retain artwork in the local content-addressed store, so a later package
catalog change does not remove their resources. Package images are checked by
size and SHA-256; damaged local copies are rejected before changing the panel.
Previewing does not write to the library.

Maintainers can regenerate the artwork and definitions with
`python tools/build_glass_themes.py` (Pillow required). Asset manifests pin the
resulting bytes. Wheel/source release audits compare all PNG bytes and verify
each theme's asset hashes. Commit updated definitions and artwork together after
regeneration; no Apple SDK or network access is required.
