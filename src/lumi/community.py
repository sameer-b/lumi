"""Opt-in curated catalog pinned to one repository commit per refresh."""
from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

from lumi import faces, face_assets
from lumi.face_assets import FaceError
from lumi.storage import PersistenceError, atomic_bytes

REPOSITORY = 'sameer-b/lumi'
CACHE_DIR = Path.home() / '.cache/lumi/community/v1'
MAX_INDEX = 256 * 1024
MAX_PACKAGE = 8 * 1024 * 1024
MAX_ENTRIES = 128
MAX_CACHED = 16
MAX_CACHE_BYTES = 64 * 1024 * 1024
_SHA = re.compile(r'[0-9a-f]{64}\Z')
_REVISION = re.compile(r'[0-9a-f]{40}\Z')
_SLUG = re.compile(r'[a-z0-9][a-z0-9-]{0,47}\Z')


class _Redirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        old, new = urllib.parse.urlparse(req.full_url), urllib.parse.urlparse(newurl)
        if new.scheme != 'https' or old.hostname != new.hostname:
            raise FaceError('Catalog redirects must stay on the original HTTPS host.')
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def _fetch(url, limit):
    if urllib.parse.urlparse(url).scheme != 'https':
        raise FaceError('Catalog requests require HTTPS.')
    opener = urllib.request.build_opener(_Redirect())
    try:
        with opener.open(urllib.request.Request(url, headers={'User-Agent': 'Lumi-community-catalog', 'Accept-Encoding': 'identity'}), timeout=10) as response:
            length = response.headers.get('Content-Length')
            if length is not None and int(length) > limit:
                raise FaceError('Catalog response exceeds its byte limit.')
            data = bytearray()
            deadline = time.monotonic() + 20
            while len(data) <= limit:
                if time.monotonic() > deadline:
                    raise FaceError('Catalog download exceeded its time limit.')
                block = response.read1(min(65536, limit + 1 - len(data)))
                if not block:
                    return bytes(data)
                data.extend(block)
            raise FaceError('Catalog response exceeds its byte limit.')
    except (OSError, ValueError) as exc:
        if isinstance(exc, FaceError):
            raise
        raise FaceError(f'Catalog download failed ({type(exc).__name__}).') from exc


def validate_index(value):
    if not isinstance(value, dict) or set(value) != {'schema_version', 'faces'} or type(value['schema_version']) is not int or value['schema_version'] != 1:
        raise FaceError('Unsupported community catalog schema.')
    entries = value['faces']
    if not isinstance(entries, list) or len(entries) > MAX_ENTRIES:
        raise FaceError('Catalog supports at most 128 Faces.')
    seen = set()
    for entry in entries:
        if not isinstance(entry, dict) or set(entry) != {'id', 'name', 'description', 'author', 'license', 'path', 'sha256', 'bytes'}:
            raise FaceError('Invalid catalog entry fields.')
        name = entry['id']
        if not isinstance(name, str) or not _SLUG.fullmatch(name) or name in seen:
            raise FaceError('Catalog IDs must be unique slugs.')
        seen.add(name)
        if entry['path'] != f'community/faces/{name}.lumiface':
            raise FaceError('Catalog paths must be canonical repository bundle paths.')
        if not isinstance(entry['sha256'], str) or not _SHA.fullmatch(entry['sha256']):
            raise FaceError('Catalog bundles require SHA-256 digests.')
        if type(entry['bytes']) is not int or not 1 <= entry['bytes'] <= MAX_PACKAGE:
            raise FaceError('Community bundles must fit 8 MiB.')
        for field, limit in [('name', 64), ('description', 300), ('author', 80), ('license', 80)]:
            text = entry[field]
            if not isinstance(text, str) or len(text) > limit or not text.isprintable() or (field != 'description' and not text):
                raise FaceError('Invalid catalog text metadata.')
    return value


@contextmanager
def _locked():
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    with (CACHE_DIR / '.lock').open('a+') as stream:
        fcntl.flock(stream, fcntl.LOCK_EX)
        yield


def _record(revision, index):
    if not isinstance(revision, str) or not _REVISION.fullmatch(revision):
        raise FaceError('Catalog revision must be a repository commit SHA.')
    return {'revision': revision, 'index': validate_index(index)}


def refresh():
    """No automatic startup networking; callers explicitly request a refresh."""
    try:
        ref = json.loads(_fetch(f'https://api.github.com/repos/{REPOSITORY}/git/ref/heads/master', 16384))
        revision = ref['object']['sha']
        if not isinstance(revision, str) or not _REVISION.fullmatch(revision):
            raise FaceError('Invalid catalog commit response.')
        index = json.loads(_fetch(f'https://raw.githubusercontent.com/{REPOSITORY}/{revision}/community/catalog.json', MAX_INDEX))
        record = _record(revision, index)
    except (FaceError, KeyError, TypeError, ValueError, RecursionError) as exc:
        try:
            with _locked():
                path = CACHE_DIR / 'index.json'
                if path.is_symlink() or path.stat().st_size > MAX_INDEX + 1024:
                    raise FaceError('Invalid cached catalog.')
                old = json.loads(path.read_bytes())
                record = _record(old['revision'], old['index'])
            return record, f'Offline cached catalog: {exc}'
        except (OSError, KeyError, TypeError, ValueError, RecursionError):
            raise FaceError(f'Community catalog unavailable: {exc}') from exc
    try:
        with _locked():
            atomic_bytes(CACHE_DIR / 'index.json', json.dumps(record).encode())
    except (OSError, PersistenceError):
        return record, 'Catalog refreshed; offline cache could not be saved.'
    return record, 'Catalog refreshed. Downloads are verified before import.'


def _prune():
    entries = []
    for path in CACHE_DIR.glob('*.lumiface'):
        if _SHA.fullmatch(path.stem) and path.is_file() and not path.is_symlink():
            info = path.stat(); entries.append((info.st_mtime_ns, path, info.st_size))
    total = sum(size for _, _, size in entries)
    count = len(entries)
    for _, path, size in sorted(entries):
        if count <= MAX_CACHED and total <= MAX_CACHE_BYTES:
            break
        path.unlink(missing_ok=True); total -= size; count -= 1


def download(record, entry):
    checked = _record(record['revision'], record['index'])
    if entry not in checked['index']['faces']:
        raise FaceError('Face is not in this pinned catalog.')
    path = CACHE_DIR / (entry['sha256'] + '.lumiface')
    data = None
    try:
        with _locked():
            data = path.read_bytes() if not path.is_symlink() and path.is_file() and path.stat().st_size == entry['bytes'] else None
            if data is not None and hashlib.sha256(data).hexdigest() != entry['sha256']:
                data = None
            if data is not None:
                os.utime(path, None)
    except OSError:
        data = None
    if data is None:
        data = _fetch(f'https://raw.githubusercontent.com/{REPOSITORY}/{record["revision"]}/{entry["path"]}', entry['bytes'])
        if len(data) != entry['bytes'] or hashlib.sha256(data).hexdigest() != entry['sha256']:
            raise FaceError('Community bundle checksum/size mismatch.')
        try:
            with _locked():
                atomic_bytes(path, data)
                _prune()
        except (OSError, PersistenceError):
            pass  # Caching is optional; verified bytes remain usable.
    return data


@contextmanager
def prepared(record, entry):
    data = download(record, entry)
    with tempfile.TemporaryDirectory(prefix='lumi-community-') as directory:
        path = Path(directory) / (entry['id'] + '.lumiface'); path.write_bytes(data)
        definition, blobs = face_assets.read_bundle(path, faces.validate)
        for key in ('id', 'name', 'description', 'author', 'license'):
            if definition.get(key, '') != entry[key]:
                raise FaceError('Community bundle metadata does not match the catalog.')
        inspected = face_assets.inspect_batch(blobs, definition.get('assets', {}))
        with face_assets.staged(blobs, definition.get('assets', {}), inspected) as root:
            faces.check_budget(definition, asset_root=root)
            yield definition, path, root


def preview(record, entry):
    with prepared(record, entry) as (definition, _, root):
        return faces.preview(definition, size=300, asset_root=root)


def install(record, entry):
    with prepared(record, entry) as (_, path, _):
        return faces.import_face(path)
