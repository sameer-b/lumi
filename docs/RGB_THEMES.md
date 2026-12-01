# RGB Faces

Open **Faces**, select **RGB · Spectrum**, **RGB · Pulse**, or **RGB · Arcade**,
then choose **Apply**. The themes work offline and preserve your current media.

![Spectrum, Pulse and Arcade previews](rgb-themes.png)

| Face | Style and font | Readings |
| --- | --- | --- |
| RGB · Spectrum | Full-spectrum neon rims, crisp white Inter clock, green/pink/cyan accents | Time, date, fastest-core frequency, CPU/GPU temperature |
| RGB · Pulse | Dark performance console, neon green headline, magenta/cyan meters, JetBrains Mono | Time, fastest-core frequency, CPU/GPU temperature, CPU/memory utilization |
| RGB · Arcade | Electric-violet Orbitron clock, red/green meter strips, rounded RGB frames | Time, date, CPU/memory utilization |

**Default font** switches to any of the twelve bundled families. The **Accent**
control colors the main frequency value in Spectrum/Pulse and the clock in Arcade.
The rainbow rim and secondary colors are original baked artwork; the accent
control does not recolor them. **MHz/GHz** controls frequency readouts, with one
decimal in GHz. Duplicate a Face to customize layers in the visual editor.
Text background settings continue to apply behind text only.

The RGB edging is static artwork. There is no color-cycling animation, hardware
RGB lighting control, wallpaper replacement or extra polling loop. Images use
the existing bounded renderer cache and normal two-second Face refresh. Opaque
card interiors keep text readable and match the panel's binary visibility mask;
media remains visible outside them. All themes are checked with normal/extreme
readings in both frequency units and with every bundled font against the panel's
conservative overlay limit.

Theme bundles carry their original card images, default font bytes and complete
font notices. Font sources/licenses are in [FONT_CREDITS.md](FONT_CREDITS.md).
Original RGB artwork is GPL-3.0-or-later. Package artwork is size/SHA-256 checked;
previews do not write library assets, and accepted snapshots retain copies across
catalog changes. Imported bundles work without the package artwork or font catalog.

Maintainers can regenerate the original card images and manifests with
`python tools/build_rgb_themes.py` (Pillow required). Commit the definitions and
checksum-addressed artwork together. Release auditing verifies all six glass/RGB
Faces' packaged image hashes and matching wheel/source PNG bytes.
