"""Theme assets remain usable offline, portable and within device limits."""
from copy import deepcopy
from unittest.mock import Mock, patch

import pytest

from lumi import face_assets, faces, font_catalog, overlay, sensors
from lumi.session import PanelSession

THEMES = ('glass-glacier', 'glass-midnight', 'glass-orchid',
          'rgb-spectrum', 'rgb-pulse', 'rgb-arcade',
          'color-sunrise', 'color-lagoon', 'color-confetti',
          'maximal-command', 'maximal-festival', 'minimal-paper', 'minimal-focus')


@pytest.fixture
def library(tmp_path, monkeypatch):
    monkeypatch.setattr(face_assets, 'ASSET_DIR', tmp_path / 'assets')
    monkeypatch.setattr(faces, 'USER_DIR', tmp_path / 'faces')
    monkeypatch.setattr(overlay, 'CONFIG_FILE', tmp_path / 'overlay.json')
    monkeypatch.setattr(sensors, 'default_sources', lambda: [])
    overlay.save_config({'enabled': False})
    return tmp_path


@pytest.mark.parametrize('slug', THEMES)
def test_themes_preview_without_writes_and_share_without_package_artwork(slug, library, monkeypatch):
    doc = faces.get('builtin:' + slug)
    for entry in font_catalog.entries():
        for unit in ('MHz', 'GHz'):
            for clock in ('12h', '24h'):
                faces.check_budget(doc, {'font_family': 'builtin:' + entry['id'], 'frequency_unit': unit, 'time_format': clock})
    faces.preview(doc)
    assert not face_assets.ASSET_DIR.exists()
    output = library / (slug + '.lumiface')
    faces.export_face('builtin:' + slug, output)
    exported, blobs = face_assets.read_bundle(output, faces.validate)
    assert len(blobs) == len(doc['assets']) + 1  # Complete default font license and bytes.
    face_id = faces.import_face(output)
    monkeypatch.setattr(face_assets, 'PACKAGED_IMAGES', library / 'no-package-artwork')
    with patch.object(font_catalog, '_catalog', return_value={}):
        faces.check_budget(faces.get(face_id))
        assert faces.preview(faces.get(face_id), size=185).getbbox()


def test_applied_glass_snapshot_survives_removed_package_artwork(library, monkeypatch):
    owner = PanelSession()
    owner.dev = Mock(width=480, height=480)
    owner.connection_state = 'ready'
    owner.playing = 'current-video'
    result = owner.apply_face('builtin:glass-midnight')
    assert result['playing'] == 'current-video'
    chosen = overlay.load_config()['face']
    assert chosen['id'] == 'builtin:glass-midnight'
    assert all((face_assets.ASSET_DIR / asset['sha256']).is_file()
               for asset in chosen['definition']['assets'].values())
    monkeypatch.setattr(face_assets, 'PACKAGED_IMAGES', library / 'no-package-artwork')
    with patch.object(font_catalog, '_catalog', return_value={}):
        faces.check_budget(chosen['definition'], chosen['options'])


def test_corrupt_package_artwork_fails_before_device_or_configuration_changes(library, monkeypatch):
    artwork = library / 'bad-artwork'
    artwork.mkdir()
    asset = next(iter(faces.get('builtin:glass-glacier')['assets'].values()))
    (artwork / (asset['sha256'] + '.png')).write_bytes(b'x' * asset['bytes'])
    monkeypatch.setattr(face_assets, 'PACKAGED_IMAGES', artwork)
    owner = PanelSession()
    owner.dev = Mock(width=480, height=480)
    owner.connection_state = 'ready'
    before = overlay.CONFIG_FILE.read_bytes()
    with pytest.raises(faces.FaceError, match='checksum changed'):
        owner.apply_face('builtin:glass-glacier')
    assert overlay.CONFIG_FILE.read_bytes() == before
    assert not owner.dev.mock_calls


def test_package_artwork_symlinks_and_explicit_staging_roots_are_not_fallbacks(library, monkeypatch):
    asset = deepcopy(next(iter(faces.get('builtin:glass-glacier')['assets'].values())))
    original = face_assets.resolve(asset)
    fake = library / 'fake-artwork'
    fake.mkdir()
    (fake / (asset['sha256'] + '.png')).symlink_to(original)
    monkeypatch.setattr(face_assets, 'PACKAGED_IMAGES', fake)
    with pytest.raises(faces.FaceError, match='artwork changed'):
        face_assets.resolve(asset)
    with pytest.raises(faces.FaceError, match='missing'):
        face_assets.resolve(asset, root=library / 'empty-stage')


@pytest.mark.parametrize('how', ['duplicate', 'editor', 'json-import'])
def test_saved_theme_copies_keep_artwork_without_first_applying(how, library, monkeypatch):
    from lumi.face_editor_model import FaceEditorModel
    import json
    if how == 'duplicate':
        saved = faces.duplicate('builtin:rgb-spectrum', 'Offline copy')
    elif how == 'editor':
        saved = FaceEditorModel(faces.get('builtin:rgb-spectrum')).save_copy('Offline edit')
    else:
        doc = faces.get('builtin:rgb-spectrum')
        doc['id'] = 'offline-json-copy'
        source = library/'face.json';source.write_text(json.dumps(doc))
        saved = faces.import_face(source)
    monkeypatch.setattr(face_assets, 'PACKAGED_IMAGES', library/'removed-package-artwork')
    with patch.object(font_catalog, '_catalog', return_value={}):
        faces.check_budget(faces.get(saved))
        assert faces.preview(faces.get(saved), size=187).getbbox()


@pytest.mark.parametrize('slug', ['minimal-paper','minimal-focus'])
def test_minimal_collections_activate_no_native_sensor_providers(slug, library):
    from lumi.sensor_hub import SensorHub
    hub = SensorHub(sources=[sensors.TimeSource(), sensors.PsutilSource()], autostart=False)
    layout = faces.compile_layout(faces.get('builtin:'+slug))
    view = hub.view(layout.keys);view.poll()
    assert all(key.startswith('clock.') for key in layout.keys)
    assert hub._needed(hub.clock()) == []
    hub.close()
