"""Restore a verified personal Lumi setup after reinstalling the OS (stdlib only)."""
import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import sys
import tempfile

PREFIXES = ('.config/lumi/', '.local/share/lumi/face-assets/', '.local/share/lumi/media/')


def relative_path(value):
    if not isinstance(value, str) or not value.startswith(PREFIXES):
        raise ValueError('Backup contains an unsupported destination.')
    path = PurePosixPath(value)
    if path.is_absolute() or any(part in ('.', '..') for part in path.parts) or str(path) != value:
        raise ValueError('Backup contains an unsafe path.')
    return Path(*path.parts)


def no_links(root, relative):
    current = root
    if current.is_symlink():
        raise ValueError('Restore refuses a symlink: ' + str(current))
    for part in relative.parts:
        current = current / part
        if current.is_symlink():
            raise ValueError('Restore refuses a symlink: ' + str(current))
    return current


def atomic_write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix='.lumi-restore-', delete=False) as stream:
        temporary = Path(stream.name)
        try:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
            stream.close()
            os.replace(temporary, path)
        finally:
            temporary.unlink(missing_ok=True)


def restore(source, home=None, replace=False, check=False):
    source = Path(source)
    home = Path.home() if home is None else Path(home)
    manifest = source / 'manifest.json'
    if manifest.is_symlink() or manifest.stat().st_size > 1024 * 1024:
        raise ValueError('Invalid backup manifest.')
    value = json.loads(manifest.read_text())
    if (not isinstance(value, dict) or value.get('schema_version') != 1
            or not isinstance(value.get('files'), list) or not 1 <= len(value['files']) <= 4096):
        raise ValueError('Unsupported personal setup backup.')
    payloads = {}
    total = 0
    for entry in value['files']:
        relative = relative_path(entry['path'])
        if relative in payloads:
            raise ValueError('Backup has duplicate files.')
        file = no_links(source / 'files', relative)
        size = entry['bytes']
        if type(size) is not int or not 0 <= size <= 64 * 1024 * 1024 or file.stat().st_size != size:
            raise ValueError('Backup file size does not match its manifest.')
        total += size
        if total > 256 * 1024 * 1024:
            raise ValueError('Personal setup exceeds the restore size limit.')
        data = file.read_bytes()
        if hashlib.sha256(data).hexdigest() != entry['sha256']:
            raise ValueError('Backup checksum failed: ' + str(relative))
        payloads[relative] = data
    media = value.get('playback_media')
    if media:
        relative = relative_path(media)
        playback = Path('.config/lumi/state.json')
        if not media.startswith('.local/share/lumi/media/') or relative not in payloads or playback not in payloads:
            raise ValueError('Backup playback media is missing.')
        saved = json.loads(payloads[playback])
        saved['path'] = str(home / relative)
        payloads[playback] = (json.dumps(saved, indent=2, sort_keys=True) + '\n').encode()
    conflicts = []
    for relative, data in payloads.items():
        destination = no_links(home, relative)
        if destination.exists() and (not destination.is_file() or destination.read_bytes() != data):
            if not destination.is_file():
                raise ValueError('Restore destination is not a regular file: ' + str(destination))
            conflicts.append(relative)
    if conflicts and not replace:
        raise ValueError('Existing settings differ. Stop Lumi and use --replace to back them up before replacing them.')
    result = {'files': len(payloads), 'bytes': total, 'checked': check, 'backup': None}
    if check:
        return result
    runtime = Path(os.environ.get('XDG_RUNTIME_DIR', '/run/user/' + str(os.getuid())))
    if (runtime / 'lumi/control.sock').exists():
        raise ValueError('Stop Lumi before restoring: systemctl --user stop lumi.service')
    if conflicts:
        stamp = datetime.now(timezone.utc).strftime('%Y%m%dT%H%M%S%fZ')
        backup = no_links(home, Path('.local/state/lumi/setup-backups') / stamp)
        for relative in conflicts:
            atomic_write(no_links(backup, relative), (home / relative).read_bytes())
        result['backup'] = str(backup)
    for relative, data in payloads.items():
        atomic_write(home / relative, data)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--source', type=Path, default=Path(__file__).resolve().parent)
    parser.add_argument('--replace', action='store_true', help='Back up and replace conflicting existing settings')
    parser.add_argument('--check', action='store_true', help='Verify the backup and destinations without writing')
    args = parser.parse_args()
    try:
        result = restore(args.source, replace=args.replace, check=args.check)
    except (OSError, ValueError, KeyError, TypeError) as exc:
        print('Lumi setup restore: ' + str(exc), file=sys.stderr)
        return 1
    print(('Verified' if args.check else 'Restored') + f" {result['files']} files ({result['bytes']:,} bytes).")
    if result['backup']:
        print('Previous files: ' + result['backup'])
    if not args.check:
        print('Start Lumi: systemctl --user enable --now lumi.service')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
