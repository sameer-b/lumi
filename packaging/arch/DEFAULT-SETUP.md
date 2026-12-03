# Default Lumi setup and personal backup

New installations start with the bundled **Performance** Face: Oxanium, 12-hour
clock, fastest-core frequency in GHz, CPU/GPU temperatures, CPU/memory load and
independent text plates. Brightness starts at the maintainer's 100% default.
Existing settings always win on upgrade.

Create a private OS-reinstall backup before wiping the current system:

```sh
python3 /usr/share/doc/lumi/backup_setup.py
```

Copy the generated archive and `.sha256` file to external storage. The archive
contains saved user Faces/assets, settings, brightness and the selected local
video. The archive is private and is not part of the public package. On the new
OS, install Lumi, extract the backup, run `python3 restore.py --check`, then
`python3 restore.py` before enabling `lumi.service`. Its standard-library
restore program verifies every file, relocates the local video path and backs
up conflicting settings when `--replace` is requested. Stop Lumi first.

Use `lumi face defaults` to apply the bundled Performance Face later. It does
not reset saved brightness or media.
