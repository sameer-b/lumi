from concurrent.futures import Future
from copy import deepcopy
import hashlib
import json
from pathlib import Path
from unittest.mock import Mock
import urllib.request

import pytest

from lumi import community, face_assets, faces

ROOT = Path(__file__).resolve().parents[1]
REVISION = 'a' * 40


@pytest.fixture
def catalog(tmp_path, monkeypatch):
    monkeypatch.setattr(community, 'CACHE_DIR', tmp_path / 'cache')
    monkeypatch.setattr(faces, 'USER_DIR', tmp_path / 'faces')
    monkeypatch.setattr(face_assets, 'ASSET_DIR', tmp_path / 'assets')
    index = json.loads((ROOT / 'community/catalog.json').read_bytes())
    return dict(revision=REVISION, index=index)


def test_shipped_catalog_is_verified_and_renderable(catalog, monkeypatch):
    assert {entry['path'] for entry in catalog['index']['faces']} == {str(path.relative_to(ROOT)) for path in (ROOT / 'community/faces').glob('*.lumiface')}
    for entry in catalog['index']['faces']:
        data = (ROOT / entry['path']).read_bytes()
        assert len(data) == entry['bytes'] and hashlib.sha256(data).hexdigest() == entry['sha256']
        monkeypatch.setattr(community, '_fetch', Mock(return_value=data))
        before = list(faces.USER_DIR.glob('*.json'))
        assert community.preview(catalog, entry).size == (300, 300)
        assert list(faces.USER_DIR.glob('*.json')) == before
        face_id = community.install(catalog, entry)
        assert faces.get(face_id)['name'] == entry['name']


def test_refresh_pins_one_commit_and_offline_fallback_is_validated(catalog, monkeypatch):
    fetch = Mock(side_effect=[json.dumps({'object': {'sha': REVISION}}).encode(), json.dumps(catalog['index']).encode()])
    monkeypatch.setattr(community, '_fetch', fetch)
    record, message = community.refresh()
    assert record == catalog
    assert f'/{REVISION}/community/catalog.json' in fetch.call_args_list[1].args[0]
    fetch.side_effect = community.FaceError('Offline')
    cached, message = community.refresh()
    assert cached == catalog and 'Offline cached' in message
    (community.CACHE_DIR / 'index.json').write_text('{}')
    with pytest.raises(community.FaceError, match='unavailable'):
        community.refresh()


@pytest.mark.parametrize('changes', [
    {'path': '../../file'}, {'sha256': 'bad'}, {'bytes': community.MAX_PACKAGE + 1},
    {'name': '<script>\ncode'}, {'url': 'https://malicious.invalid'}, {'id': '../bad'},
])
def test_unsafe_catalog_metadata_is_rejected(catalog, changes):
    index = deepcopy(catalog['index']); index['faces'][0].update(changes)
    with pytest.raises(community.FaceError):
        community.validate_index(index)


def test_download_checks_cache_integrity_and_bounds_and_rejects_wrong_metadata(catalog, monkeypatch):
    entry = catalog['index']['faces'][0]
    data = (ROOT / entry['path']).read_bytes()
    fetch = Mock(return_value=data); monkeypatch.setattr(community, '_fetch', fetch)
    assert community.download(catalog, entry) == data
    fetch.reset_mock(); assert community.download(catalog, entry) == data
    fetch.assert_not_called()
    (community.CACHE_DIR / (entry['sha256'] + '.lumiface')).write_bytes(b'bad')
    assert community.download(catalog, entry) == data
    fetch.assert_called_once()
    monkeypatch.setattr(community, 'MAX_CACHED', 1)
    other = catalog['index']['faces'][1]
    fetch.return_value = (ROOT / other['path']).read_bytes()
    community.download(catalog, other)
    assert len(list(community.CACHE_DIR.glob('*.lumiface'))) == 1
    (community.CACHE_DIR / (other['sha256'] + '.lumiface')).unlink()
    fetch.return_value = b'corrupt'
    with pytest.raises(community.FaceError, match='checksum'):
        community.download(catalog, other)
    false = deepcopy(catalog); false['index']['faces'][0]['name'] = 'Imposter'
    fetch.return_value = data
    with pytest.raises(community.FaceError, match='metadata'):
        community.install(false, false['index']['faces'][0])


def test_catalog_redirects_cannot_downgrade_or_change_hosts():
    request = urllib.request.Request('https://raw.githubusercontent.com/sameer-b/lumi/x')
    redirect = community._Redirect()
    for url in ('http://raw.githubusercontent.com/x', 'https://example.invalid/evil'):
        with pytest.raises(community.FaceError):
            redirect.redirect_request(request, None, 302, '', {}, url)


def test_http_stream_bounds_and_deadline(monkeypatch):
    response = Mock(); response.headers = {}; response.__enter__ = Mock(return_value=response); response.__exit__ = Mock(return_value=False)
    response.read1.side_effect = [b'ab', b'cd']
    monkeypatch.setattr(community.urllib.request, 'build_opener', Mock(return_value=Mock(open=Mock(return_value=response))))
    with pytest.raises(community.FaceError, match='byte limit'):
        community._fetch('https://example.invalid', 3)
    response.read1.side_effect = [b'a', b'b']
    monkeypatch.setattr(community.time, 'monotonic', Mock(side_effect=[0, 0, 21]))
    with pytest.raises(community.FaceError, match='time limit'):
        community._fetch('https://example.invalid', 10)


def test_browser_is_async_and_only_explicit_import_applies(catalog, monkeypatch, qt_app):
    from PIL import Image
    from lumi.community_ui import CommunityBrowser
    monkeypatch.setattr(community, 'refresh', lambda: (catalog, 'Ready'))
    monkeypatch.setattr(community, 'preview', lambda *args: Image.new('RGBA', (300, 300)))
    monkeypatch.setattr(community, 'install', lambda *args: 'user:focus-clock')
    browser = CommunityBrowser(); imported = Mock(); browser.imported.connect(imported)
    try:
        browser._future.result(timeout=2); browser._poll()
        browser._future.result(timeout=2); browser._poll()
        assert browser.entries.count() == 2 and not browser.image.pixmap().isNull()
        imported.assert_not_called()
        browser._install(True)
        browser._future.result(timeout=2); browser._poll()
        imported.assert_called_once_with('user:focus-clock', True)
        assert browser._closed
    finally:
        browser._shutdown(); browser.deleteLater(); qt_app.processEvents()
