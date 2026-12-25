# Native Rust package qualification

This candidate builds the `port/full-rust` rewrite. It has not been accepted into
an official Arch repository and is not a replacement for the qualified stable
Lumi release yet. Feature, visual, codec, migration, and physical-panel gates are
tracked in `docs/RUST_PORT_STATUS.md` in the source archive.

The package contains a native desktop/CLI/service executable and embedded Face,
font, artwork and default-profile resources. It requires no Python interpreter,
venv, Qt/PySide, NumPy, Pillow, or FFmpeg. NVIDIA and lm-sensors commands remain
optional telemetry providers. Hardware access uses the same packaged 70-lumi
rules and user service policy as the stable pacman package.

Native file selection uses the desktop portal and system D-Bus library. Install
the portal backend for your desktop (for example, xdg-desktop-portal-gtk when
none is provided). Manual path entry remains available without a working portal.

The native host retries graphics initialization once with software rendering if
the normal graphics context fails. Wayland and X11 fallback have real-window
qualification on the development system; other desktop/driver combinations
remain part of release qualification.

The qualification package conflicts with `lumi` and installs `/usr/bin/lumi`.
Building it does not install it or change a running service. Do not use the
private `lumi install` / `rollback` / `uninstall` commands to manage a pacman-owned executable;
use pacman with previously verified packages. The private installer recognizes
package ownership and refuses that operation.

For a separately installed private native copy, `lumi uninstall` keeps settings,
Faces and saved media; `--purge` removes personal data. Empty installation lock
files remain for safe later installation. `--keep-udev` retains the source-only
99-lumi rule and `--keep-linger` retains linger without an interactive question.
Only an identified private service/manual owner can be stopped. This command
does not remove the package-managed 70-lumi rule or package files.

## Build

Copy `PKGBUILD.rust` to a temporary build directory as `PKGBUILD`, together with
this document, and run `makepkg`. The recipe pins and hashes its source archive,
uses the lockfile, runs Rust tests offline after fetching dependencies, validates
the desktop entry, and collects notices from the selected native dependency tree.
Default desktop builds include explicit-refresh community HTTPS using Rustls's
Ring provider. Startup and bundled examples remain offline. Ring and the shared
FreeType/HarfBuzz font engines are declared third-party native dependencies,
per the port plan. The packaged application and its Rust qualification checks
run without Python. Reference Python code remains in the development source
until the remaining port gates close. Media conversion invokes neither FFmpeg
nor Python.

## Personal setup across OS reinstalls

Create a private backup with `lumi setup-backup --output /external/lumi.tar.gz`.
Keep the archive and adjacent `.sha256` file off the OS disk. The backup includes
settings, user Faces/assets, application records, and the selected local video.

After installing a qualified native release, leave its service stopped and run:

```
lumi setup-restore --source /external/lumi.tar.gz --check
lumi setup-restore --source /external/lumi.tar.gz
```

Use `--replace` to preserve and replace differing existing settings. Native restore
also accepts an extracted stable-format backup directory. It checks paths, sizes,
and hashes before writing, relocates the video path, and refuses an active owner.
Start the service afterward with `systemctl --user enable --now lumi.service`.
Keep existing stable backups until native migration and physical restore are
qualified. Never distribute a personal backup publicly as package resources.

## Package inspection

The native package contains no Python files or interpreter environment. Display
libraries are loaded dynamically, and systemd is invoked for lifecycle commands;
static ELF dependency scanners can report these runtime dependencies as unused.
Retain them. This development machine has the 20240728 Arch `licenses` data,
which lacks the valid `Ubuntu-font-1.0` SPDX identifier used by an embedded GUI
font. The identifier is listed by the [official SPDX license list](https://spdx.org/licenses/Ubuntu-font-1.0.html).
A namcap run using current official SPDX identifiers in a read-only namespace
removes that stale-data error; it does not modify the host license database.
