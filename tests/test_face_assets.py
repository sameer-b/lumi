from copy import deepcopy
from datetime import datetime
from io import BytesIO
import hashlib
import json
from pathlib import Path
import stat
import zipfile
from unittest.mock import Mock, patch

import pytest
from PIL import Image

from lumi import face_assets as assets, faces, overlay, sensors
from lumi.session import PanelSession
from lumi.widgets import DrawContext


@pytest.fixture
def library(tmp_path, monkeypatch):
    monkeypatch.setattr(assets, 'ASSET_DIR', tmp_path / 'assets')
    monkeypatch.setattr(faces, 'USER_DIR', tmp_path / 'faces')
    monkeypatch.setattr(overlay, 'CONFIG_FILE', tmp_path / 'overlay.json')
    monkeypatch.setattr(sensors, 'default_sources', lambda: [])
    assets._VERIFIED.clear()
    faces._PREVIEWS.clear()
    return tmp_path


def document():
    doc = faces.get('builtin:minimal-clock')
    doc.update(schema_version=2, assets={})
    return doc


def image_asset(doc, data=None):
    if data is None:
        stream = BytesIO()
        Image.new('RGBA', (16, 16), (230, 20, 70, 128)).save(stream, 'PNG')
        data = stream.getvalue()
    doc['assets']['logo'] = dict(path='assets/logo.png', kind='image', sha256=hashlib.sha256(data).hexdigest(),
        bytes=len(data), author='Artist', license='CC0-1.0', notice='Preserve attribution\nExample')
    doc['layout']['widgets'].insert(0, dict(type='image', asset='logo', pos=[20, 20], size=[16, 16], anchor='nw'))
    return {'logo': data}


def bundle(path, doc, blobs, extra=None):
    with zipfile.ZipFile(path, 'w', compression=zipfile.ZIP_DEFLATED) as archive:
        archive.writestr('face.json', json.dumps(doc))
        for name, data in blobs.items():
            archive.writestr(doc['assets'][name]['path'], data)
        for name, data in (extra or {}).items():
            archive.writestr(name, data)
    return path


def test_image_bundle_real_decoder_roundtrip_and_alpha(library):
    doc = document()
    blobs = image_asset(doc)
    path = bundle(library / 'shared.lumiface', doc, blobs)
    face_id = faces.import_face(path)
    assert faces.get(face_id) == faces.validate(doc)
    rendered = faces.compile_layout(doc).render(DrawContext(480, datetime.now(), faces.sample_metrics()))
    assert rendered.getpixel((20, 20)) == (230, 20, 70, 128)
    faces.export_face(face_id, library / 'export.lumiface')
    definition, exported = assets.read_bundle(library / 'export.lumiface', faces.validate)
    assert definition == faces.validate(doc)
    assert exported == blobs
    assert definition['assets']['logo']['notice'] == 'Preserve attribution\nExample'
    assert faces.import_face(library / 'export.lumiface') == face_id
    with pytest.raises(faces.FaceError, match='must be exported'):
        faces.export_face(face_id, library / 'bad.json')


def test_real_font_decode_and_embedded_render(library):
    candidates = [Path('/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf'),
                  Path('/usr/share/fonts/TTF/DejaVuSans.ttf'),
                  Path('/usr/share/fonts/gsfonts/NimbusSans-Regular.otf')]
    font = next((path for path in candidates if path.exists()), None)
    if font is None:
        pytest.skip('No fixture font installed')
    doc = document()
    data = font.read_bytes()
    desc = dict(path='assets/font' + font.suffix, kind='font', sha256=hashlib.sha256(data).hexdigest(), bytes=len(data),
                author='DejaVu contributors', license='Bitstream-Vera-and-DejaVu')
    doc['assets']['font'] = desc
    doc['layout']['widgets'][0]['font'] = 'font'
    faces.import_face(bundle(library / 'font.lumiface', doc, {'font': data}))
    assert assets.resolve(desc).read_bytes() == data
    assert faces.preview(doc).getbbox()


@pytest.mark.parametrize('mutate', [
    lambda d: d['assets']['logo'].update(path='../outside.png'),
    lambda d: d['assets']['logo'].update(path='/tmp/logo.png'),
    lambda d: d['assets']['logo'].update(bytes=assets.MAX_IMAGE + 1),
    lambda d: d['assets']['logo'].update(sha256='bad'),
    lambda d: d['assets']['logo'].update(license=''),
    lambda d: d['assets']['logo'].update(url='https://example.invalid/logo'),
    lambda d: d['layout']['widgets'][0].update(asset='absent'),
])
def test_bad_asset_manifests_rejected(library, mutate):
    doc = document()
    image_asset(doc)
    mutate(doc)
    with pytest.raises(faces.FaceError):
        faces.validate(doc)
    assert not assets.ASSET_DIR.exists()


@pytest.mark.parametrize('failure', ['checksum', 'extra', 'duplicate', 'symlink', 'corrupt', 'comment'])
def test_bad_bundles_leave_library_and_assets_unpublished(library, failure):
    doc = document()
    blobs = image_asset(doc, b'not an image' if failure == 'corrupt' else None)
    if failure == 'checksum':
        blobs['logo'] = b'X' * len(blobs['logo'])
    path = bundle(library / 'bad.lumiface', doc, blobs, {'../outside': b'bad'} if failure == 'extra' else None)
    if failure in ('duplicate', 'symlink', 'comment'):
        with zipfile.ZipFile(path, 'a') as archive:
            if failure == 'duplicate':
                with pytest.warns(UserWarning):
                    archive.writestr('face.json', json.dumps(doc))
            elif failure == 'symlink':
                info = zipfile.ZipInfo('link')
                info.external_attr = (stat.S_IFLNK | 0o777) << 16
                archive.writestr(info, b'/etc/passwd')
            else:
                archive.comment = b'unsupported'
    with pytest.raises(faces.FaceError):
        faces.import_face(path)
    assert not assets.ASSET_DIR.exists()
    assert not list(faces.USER_DIR.glob('*.json'))


def test_budget_rejection_never_publishes_assets(library):
    doc = document()
    blobs = image_asset(doc)
    doc['layout']['widgets'] = [doc['layout']['widgets'][0]] + [
        dict(type='plate', rect=[i * 14, 0, 7, 480]) for i in range(31)]
    with pytest.raises(faces.FaceError, match='too complex'):
        faces.import_face(bundle(library / 'complex.lumiface', doc, blobs))
    assert not assets.ASSET_DIR.exists()


def test_changed_asset_invalidates_preview_and_renderer_preserves_previous_frame(library):
    doc = document()
    blobs = image_asset(doc)
    faces.import_face(bundle(library / 'ok.lumiface', doc, blobs))
    faces.preview(doc)
    renderer = overlay.OverlayRenderer(dict(layout='face', face=dict(definition=doc, options={})))
    device = Mock()
    assert renderer.tick(device)
    previous = renderer._prev.copy()
    device.reset_mock()
    assets.resolve(doc['assets']['logo']).write_bytes(b'changed')
    with pytest.raises(faces.FaceError):
        faces.preview(doc)
    assert renderer.tick(device) is False
    device.push_overlay_frame.assert_not_called()
    assert (renderer._prev == previous).all()


def test_missing_saved_asset_fails_before_opening_device(library):
    doc = document()
    image_asset(doc)
    cfg = dict(enabled=True, layout='face', face=dict(definition=doc, options={}))
    with patch.object(overlay, 'load_config', return_value=cfg), patch('lumi.session.Device') as device:
        with pytest.raises(faces.FaceError):
            PanelSession().connect()
    device.assert_not_called()


def test_decoder_timeout_is_reported_and_legacy_json_still_works(library, monkeypatch):
    import subprocess
    doc = document()
    blobs = image_asset(doc)
    monkeypatch.setattr(assets.subprocess, 'run', Mock(side_effect=subprocess.TimeoutExpired('decoder', 10)))
    with pytest.raises(faces.FaceError, match='TimeoutExpired'):
        assets.inspect_batch(blobs, doc['assets'])
    faces.export_face('builtin:minimal-clock', library / 'legacy.json')
    assert faces.import_face(library / 'legacy.json') == 'user:minimal-clock'


@pytest.mark.parametrize('kind', [[], {}, ['image']])
def test_invalid_asset_kind_is_a_validation_error(kind):
    from lumi.face_assets import FaceError, validate_manifest
    asset={'path':'assets/test.png','kind':kind,'sha256':'0'*64,'bytes':1,
           'author':'Test','license':'GPL-3.0-or-later'}
    with pytest.raises(FaceError):
        validate_manifest({'test':asset})
