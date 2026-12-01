# Offline Face collections

![Seven new colorful, maximalist and minimalist Faces](face-collections.png)

| Collection | Faces | Content |
| --- | --- | --- |
| Color | Sunrise, Lagoon, Confetti | Warm clock/CPU cards, aquatic telemetry, playful utilization strips |
| Maximal | Command, Festival | Dense performance dashboards with clock, fastest-core frequency, temperatures and utilization |
| Minimal | Paper, Focus | Clock/date only; no native sensor polling |

Sixteen built-in Faces ship offline, including the existing Glass and RGB sets.
Type a name or descriptive word in gallery search; multiple words narrow results.
Filters offer Built-in, My faces, Clocks only and Performance. Clocks only excludes
layouts with CPU/GPU/memory roles. Ctrl+F focuses search; Enter moves to results;
arrow keys browse previews and Enter applies. Clicking a Face applies it over your
current media with the normal queued/applying feedback. No match means no action.

Duplicate a built-in once, then Save / Save and apply edits it in place. Choose
fonts and per-text backgrounds/borders in the editor. Export `.lumiface` to share
a complete attributed copy; no remote account, code or package artwork is needed
to import it. Gallery refresh preserves search; explicit saved/imported selections
clear filters so the new entry is visible.

Artwork is static and cached, not real-time blur or hardware lighting control.
These themes do not change the compositor's opacity limits. The generator is
`tools/build_collection_themes.py`; regeneration is deterministic and writes
content-addressed artwork plus schema-7 manifests. All font choices are existing
bundled OFL families; artwork is original GPL-3.0-or-later with notices in exports.
