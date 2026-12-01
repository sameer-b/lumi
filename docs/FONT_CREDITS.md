# Bundled open-source fonts

These unmodified font binaries are distributed under the SIL Open Font License 1.1.
Each family’s complete copyright/license notice is included beside the font, in wheel license metadata, and in exported Faces that use it.
The application code remains GPL-3.0-or-later. Font files retain OFL-1.1; neither the files nor their names were modified.

All families were fetched from the pinned Google Fonts revision `3be84ecb1cb6f259e6766badc72d86fcb28f5232`.
Catalog SHA-256 hashes and source URLs are shipped in `lumi/font_data/catalog.json`. Variable fonts use their named Regular instance at render time; the binaries remain unchanged.

| Family | Category | Upstream font | License and copyright |
| --- | --- | --- | --- |
| Inter | Sans | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/inter/Inter%5Bopsz%2Cwght%5D.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/inter/OFL.txt) |
| Roboto | Sans | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/roboto/Roboto%5Bwdth%2Cwght%5D.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/roboto/OFL.txt) |
| Open Sans | Sans | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/opensans/OpenSans%5Bwdth%2Cwght%5D.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/opensans/OFL.txt) |
| Atkinson Hyperlegible | Sans | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/atkinsonhyperlegible/AtkinsonHyperlegible-Regular.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/atkinsonhyperlegible/OFL.txt) |
| JetBrains Mono | Monospace | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/jetbrainsmono/JetBrainsMono%5Bwght%5D.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/jetbrainsmono/OFL.txt) |
| Roboto Mono | Monospace | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/robotomono/RobotoMono%5Bwght%5D.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/robotomono/OFL.txt) |
| Fira Code | Monospace | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/firacode/FiraCode%5Bwght%5D.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/firacode/OFL.txt) |
| IBM Plex Mono | Monospace | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/ibmplexmono/IBMPlexMono-Regular.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/ibmplexmono/OFL.txt) |
| Source Code Pro | Monospace | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/sourcecodepro/SourceCodePro%5Bwght%5D.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/sourcecodepro/OFL.txt) |
| Space Grotesk | Sans | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/spacegrotesk/SpaceGrotesk%5Bwght%5D.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/spacegrotesk/OFL.txt) |
| Orbitron | Display | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/orbitron/Orbitron%5Bwght%5D.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/orbitron/OFL.txt) |
| Oxanium | Display | [Pinned source](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/oxanium/Oxanium%5Bwght%5D.ttf) | [OFL notice](https://raw.githubusercontent.com/google/fonts/3be84ecb1cb6f259e6766badc72d86fcb28f5232/ofl/oxanium/OFL.txt) |

The complete notices also live under `src/lumi/font_data/*-OFL.txt` in the source archive. Font coverage varies by family; check the live preview for the characters you use.
No runtime font download or system font installation is required. The picker registers only the twelve verified packaged families with Qt; imported Face fonts use the normal bounded import/renderer path.
