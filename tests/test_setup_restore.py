import hashlib
import importlib.util
import json
from pathlib import Path

import pytest

backup_spec = importlib.util.spec_from_file_location('backup_setup', Path(__file__).parents[1] / 'tools/backup_setup.py')
backup_setup = importlib.util.module_from_spec(backup_spec)
backup_spec.loader.exec_module(backup_setup)

spec = importlib.util.spec_from_file_location('restore_setup', Path(__file__).parents[1] / 'tools/restore_setup.py')
restore_setup = importlib.util.module_from_spec(spec)
spec.loader.exec_module(restore_setup)


def backup(tmp_path, monkeypatch):
    source = tmp_path / 'backup'
    home = tmp_path / 'new-home'
    monkeypatch.setenv('XDG_RUNTIME_DIR', str(tmp_path / 'runtime'))
    contents = {'.config/lumi/state.json': json.dumps({'kind': 'video', 'path': '/old/home/video.mp4', 'device_name': '/mnt/SDCARD/video/clip.mp4'}).encode(), '.local/share/lumi/media/clip.mp4': b'test video', '.config/lumi/brightness': b'100\n'}
    files = []
    for name, data in contents.items():
        path = source / 'files' / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        files.append({'path': name, 'bytes': len(data), 'sha256': hashlib.sha256(data).hexdigest()})
    (source / 'manifest.json').write_text(json.dumps({'schema_version': 1, 'files': files, 'playback_media': '.local/share/lumi/media/clip.mp4'}))
    return source, home


def test_restore_relocates_media_and_backs_up_conflicting_settings(tmp_path, monkeypatch):
    source, home = backup(tmp_path, monkeypatch)
    assert restore_setup.restore(source, home, check=True)['checked']
    assert not home.exists()
    restore_setup.restore(source, home)
    saved = json.loads((home / '.config/lumi/state.json').read_text())
    assert saved['path'] == str(home / '.local/share/lumi/media/clip.mp4')
    assert saved['device_name'] == '/mnt/SDCARD/video/clip.mp4'
    brightness = home / '.config/lumi/brightness'
    brightness.write_text('33\n')
    with pytest.raises(ValueError, match='Existing settings differ'):
        restore_setup.restore(source, home)
    assert brightness.read_text() == '33\n'
    result = restore_setup.restore(source, home, replace=True)
    assert (Path(result['backup']) / '.config/lumi/brightness').read_text() == '33\n'
    assert brightness.read_text() == '100\n'


@pytest.mark.parametrize('failure', ['checksum', 'traversal', 'symlink', 'running'])
def test_restore_refuses_unsafe_or_running_targets_before_writing(tmp_path, monkeypatch, failure):
    source, home = backup(tmp_path, monkeypatch)
    manifest = source / 'manifest.json'
    value = json.loads(manifest.read_text())
    if failure == 'checksum':
        value['files'][0]['sha256'] = '0' * 64
    elif failure == 'traversal':
        value['files'][0]['path'] = '.config/lumi/../../outside'
    elif failure == 'symlink':
        home.mkdir()
        (home / '.config').symlink_to(tmp_path / 'elsewhere')
    else:
        socket = tmp_path / 'runtime/lumi/control.sock'
        socket.parent.mkdir(parents=True)
        socket.touch()
    manifest.write_text(json.dumps(value))
    with pytest.raises(ValueError):
        restore_setup.restore(source, home)
    assert not (home / '.config/lumi/state.json').exists()


def test_backup_current_setup_and_restore_relocated_media(tmp_path, monkeypatch):
    monkeypatch.setenv('XDG_RUNTIME_DIR', str(tmp_path / 'runtime'))
    home = tmp_path / 'home'
    config = home / '.config/lumi'
    config.mkdir(parents=True)
    (config / 'state.json').write_text(json.dumps({'kind': 'video', 'path': '/old/home/.local/share/lumi/media/current.mp4', 'device_name': '/mnt/SDCARD/video/current.mp4'}))
    (config / 'overlay.json').write_text('{"layout":"face"}')
    (config / 'overlay.json.bak').write_text('{"layout":"clock"}')
    (config / 'overlay.json.lock').touch()
    assets = home / '.local/share/lumi/face-assets'
    assets.mkdir(parents=True)
    (assets / 'face.bin').write_bytes(b'face')
    media = home / '.local/share/lumi/media/current.mp4'
    media.parent.mkdir(parents=True)
    media.write_bytes(b'current-video')
    archive = tmp_path / 'private.tar.gz'
    result = backup_setup.create(archive, home=home)
    with pytest.raises(FileExistsError):
        backup_setup.create(archive, home=home)
    assert result['files'] == 5
    assert Path(str(archive) + '.sha256').exists()
    extracted = tmp_path / 'unpacked'
    extracted.mkdir()
    import tarfile
    with tarfile.open(archive) as tar:
        tar.extractall(extracted, filter='data')
    source = next(extracted.iterdir())
    new_home = tmp_path / 'new-home'
    restored = restore_setup.restore(source, new_home)
    assert restored['files'] == 5
    state = json.loads((new_home / '.config/lumi/state.json').read_text())
    assert state['path'] == str(new_home / '.local/share/lumi/media/current.mp4')
    assert state['device_name'] == '/mnt/SDCARD/video/current.mp4'
    assert (new_home / '.config/lumi/overlay.json.bak').read_text() == '{"layout":"clock"}'
    assert not (new_home / '.config/lumi/overlay.json.lock').exists()
