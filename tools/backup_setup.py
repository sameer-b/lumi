"""Create a private, checksummed Lumi settings/media backup for OS reinstalls."""
import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import sys
import tarfile
import tempfile

PREFIXES = ('.config/lumi/', '.local/share/lumi/face-assets/', '.local/share/lumi/media/')
MAX_FILES = 4096
MAX_TOTAL = 256 * 1024 * 1024


def relative_path(value):
    if not isinstance(value, str) or not value.startswith(PREFIXES):
        raise ValueError('Personal backup path is outside Lumi settings, Face assets or local media.')
    path = PurePosixPath(value)
    if path.is_absolute() or any(part in ('.', '..') for part in path.parts) or str(path) != value:
        raise ValueError('Personal backup contains an unsafe path.')
    return Path(*path.parts)


def selected_media(home, explicit=None):
    if explicit is not None:
        path = Path(explicit).expanduser()
        try:
            return path.resolve(strict=True).relative_to(home.resolve() / '.local/share/lumi/media')
        except (OSError, ValueError) as exc:
            raise ValueError('Selected video must be inside ~/.local/share/lumi/media.') from exc
    state = home / '.config/lumi/state.json'
    if not state.is_file():
        raise ValueError('No saved video selection exists. Use --media PATH to select a panel-ready local video.')
    value = json.loads(state.read_text())
    if not isinstance(value, dict) or value.get('kind') != 'video':
        raise ValueError('The saved Lumi selection is not a video. Use --media PATH to choose a video.')
    candidate = Path(value.get('path', '')).expanduser()
    if not candidate.is_file():
        name = Path(value.get('device_name') or value.get('path', '')).name
        candidate = home / '.local/share/lumi/media' / name
    try:
        return candidate.resolve(strict=True).relative_to(home.resolve() / '.local/share/lumi/media')
    except (OSError, ValueError) as exc:
        raise ValueError('The selected video is not available under ~/.local/share/lumi/media. Copy it there or use --media PATH.') from exc


def create(destination, home=None, media=None):
    home = Path.home().resolve() if home is None else Path(home).resolve()
    selected = selected_media(home, media)
    selected = relative_path('.local/share/lumi/media/' + selected.as_posix())
    files = {}
    for directory in (home / '.config/lumi', home / '.local/share/lumi/face-assets'):
        if directory.is_symlink():
            raise ValueError('Cannot back up a symlinked Lumi data directory: ' + str(directory))
        if not directory.exists():
            continue
        for path in sorted(directory.rglob('*')):
            if path.is_symlink():
                if path.is_dir():
                    raise ValueError('Cannot back up a symlinked directory: ' + str(path))
                data = path.read_bytes()
            elif path.is_file() and not path.name.endswith('.lock'):
                data = path.read_bytes()
            else:
                continue
            relative = relative_path(path.relative_to(home).as_posix())
            files[relative] = data
    chosen = home / selected
    if chosen.is_symlink() or not chosen.is_file():
        raise ValueError('Selected local video must be a regular, non-symlink file.')
    files[selected] = chosen.read_bytes()
    if not 1 <= len(files) <= MAX_FILES:
        raise ValueError('Personal backup has an unsupported number of files.')
    total = sum(map(len, files.values()))
    if total > MAX_TOTAL:
        raise ValueError('Personal backup exceeds the 256 MiB size limit.')

    destination = Path(destination).expanduser()
    if destination.suffix != '.gz' or not destination.name.endswith('.tar.gz'):
        destination = destination.with_suffix('.tar.gz')
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.exists() or destination.is_symlink():
        raise FileExistsError('Backup already exists; choose a new output path.')
    temporary_root = Path(tempfile.mkdtemp(prefix='.lumi-backup-', dir=destination.parent))
    try:
        bundle = temporary_root / 'lumi-personal-setup'
        (bundle / 'files').mkdir(parents=True, mode=0o700)
        entries = []
        for relative, data in sorted(files.items(), key=lambda item: item[0].as_posix()):
            target = bundle / 'files' / relative
            target.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
            target.write_bytes(data)
            target.chmod(0o600)
            entries.append({'path': relative.as_posix(), 'bytes': len(data), 'sha256': hashlib.sha256(data).hexdigest()})
        manifest = {'schema_version': 1, 'created_at': datetime.now(timezone.utc).isoformat(),
                    'files': entries, 'playback_media': selected.as_posix()}
        (bundle / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
        (bundle / 'manifest.json').chmod(0o600)
        source = Path(__file__).resolve().parent
        shutil.copyfile(source / 'restore_setup.py', bundle / 'restore.py')
        licenses = (source.parent / 'LICENSE', Path('/usr/share/licenses/lumi/LICENSE'))
        license_file = next((path for path in licenses if path.is_file()), None)
        if license_file is None:
            raise ValueError('The Lumi license file is missing from this installation.')
        shutil.copyfile(license_file, bundle / 'LICENSE')
        (bundle / 'README.txt').write_text('''PERSONAL LUMI SETUP — keep the archive and checksum off the OS disk before reinstalling.

Contains your current configuration, every user Face and stored Face asset, settings backups, brightness, application record, and your selected local video. Public Lumi ships the Performance settings as a first-run default, without this private video or personal gallery.

After reinstalling:
1. Install Lumi. For the private installer use ./install.sh --no-daemon. For the pacman build follow docs/INSTALL-ARCH.md and leave the service stopped.
2. Extract this archive, open its folder in a terminal and run: python3 restore.py --check
3. If Lumi is running, stop it: systemctl --user stop lumi.service
4. Restore: python3 restore.py
5. Start: systemctl --user enable --now lumi.service

Restore verifies each file's path, size and SHA256 before writing. It adjusts the source-video path for the new account and preserves the panel's stored video name. On the same panel, the stored video normally remains available. If panel storage was erased, re-upload the included source video with the lumi video command for your saved filename.

If the new installation already has settings you want replaced, stop Lumi and use python3 restore.py --replace. Differing files are copied to ~/.local/state/lumi/setup-backups/ before replacement. Restore refuses symlinked paths and an active control socket. It uses only Python's standard library and does not change service or USB policy.

This archive is private. Copy both it and the adjacent .sha256 file to external storage before wiping the OS disk. It contains your video, Face files, settings, application timestamp and media history.
''')
        archive_stage = temporary_root / 'backup.tar.gz'
        with tarfile.open(archive_stage, 'w:gz') as archive:
            archive.add(bundle, arcname=bundle.name)
        os.chmod(archive_stage, 0o600)
        digest = hashlib.sha256(archive_stage.read_bytes()).hexdigest()
        os.link(archive_stage, destination)
        checksum = destination.with_name(destination.name + '.sha256')
        with checksum.open('x') as stream:
            stream.write(digest + '  ' + destination.name + '\n')
        checksum.chmod(0o600)
        return {'archive': str(destination), 'sha256': digest, 'bytes': destination.stat().st_size,
                'files': len(entries), 'payload_bytes': total, 'playback_media': selected.as_posix()}
    finally:
        shutil.rmtree(temporary_root, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, help='New private .tar.gz path (defaults to Documents with a timestamp)')
    parser.add_argument('--media', type=Path, help='Select a panel-ready video inside ~/.local/share/lumi/media')
    args = parser.parse_args()
    home = Path.home()
    stamp = datetime.now().strftime('%Y%m%d-%H%M%S')
    output = args.output or home / 'Documents' / ('lumi-personal-setup-' + stamp + '.tar.gz')
    try:
        result = create(output, home=home, media=args.media)
    except (OSError, ValueError, KeyError, TypeError) as exc:
        print('Lumi setup backup: ' + str(exc), file=sys.stderr)
        return 1
    print(f"Created private backup: {result['archive']} ({result['files']} files, {result['payload_bytes']:,} bytes).")
    print('SHA256: ' + result['sha256'])
    print('Copy the archive and checksum to external storage before reinstalling the OS.')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
