"""Offline, licensed font catalog and portable selectors."""
from copy import deepcopy
from functools import lru_cache
import hashlib
import json
from pathlib import Path

from lumi.cache import ByteCache
from lumi.storage import ConfigError

FONT_DIR=Path(__file__).with_name('font_data')
_VERIFIED=ByteCache(max_entries=32,max_bytes=16384)


@lru_cache(maxsize=1)
def _catalog():
    entries=json.loads((FONT_DIR/'catalog.json').read_text())['fonts']
    return {entry['id']:entry for entry in entries}


def entries():
    return [deepcopy(entry) for entry in _catalog().values()]


def get(font_id):
    try:return deepcopy(_catalog()[font_id])
    except (KeyError,TypeError) as exc:raise ConfigError('Choose a bundled or Face font from the font picker.') from exc


def path(font_id):
    entry=get(font_id);file=FONT_DIR/entry['file']
    if file.is_symlink():raise ConfigError('Bundled font path changed; reinstall Lumi to repair it.')
    info=file.stat();key=(str(file),entry['sha256'],info.st_size,info.st_mtime_ns,info.st_ino)
    if _VERIFIED.get(key) is None:
        if info.st_size!=entry['bytes'] or hashlib.sha256(file.read_bytes()).hexdigest()!=entry['sha256']:
            raise ConfigError('Bundled font changed; reinstall Lumi to repair it.')
        _VERIFIED.put(key,True,256)
    return file


def asset(font_id):
    entry=get(font_id)
    return {'path':'assets/lumi-'+font_id+'.ttf','kind':'font','sha256':entry['sha256'],'bytes':entry['bytes'],
            'author':entry['author'],'license':entry['license'],'notice':(FONT_DIR/entry['license_file']).read_text()}


def packaged_path(description):
    if description.get('kind')=='font':
        for entry in _catalog().values():
            if description.get('sha256')==entry['sha256'] and description.get('bytes')==entry['bytes']:
                return path(entry['id'])
    return None


def attach(definition,font_id):
    """Declare a package font without writing library data during previews."""
    entry=get(font_id);description=asset(font_id)
    assets=definition.setdefault('assets',{})
    for name,existing in assets.items():
        if (existing.get('kind')=='font' and existing.get('sha256')==description['sha256']
                and all(existing.get(k,'')==description.get(k,'') for k in ('author','license','notice'))):
            return name
    name='lumi-'+font_id;number=2
    while name in assets:
        name='lumi-'+font_id+'-'+str(number);number+=1
    if len(assets)>=16:raise ConfigError('This Face already has 16 assets; remove an unused asset before adding a font.')
    description['path']='assets/'+name+'.ttf';assets[name]=description
    return name


def materialize(definition):
    """Persist accepted font choices so old snapshots survive catalog upgrades."""
    from lumi import face_assets
    for name,description in definition.get('assets',{}).items():
        file=packaged_path(description)
        if file is None:continue
        destination=face_assets.ASSET_DIR/description['sha256']
        if destination.is_file() and not destination.is_symlink() and destination.stat().st_size==description['bytes']:
            if hashlib.sha256(destination.read_bytes()).hexdigest()==description['sha256']:continue
        entry=next(e for e in _catalog().values() if e['sha256']==description['sha256'])
        face_assets.install({name:file.read_bytes()},{name:description},
            inspected={name:{'kind':'font','family':entry['validated_family']}})


def label(selector,definition=None):
    if not selector or selector=='face':return 'Face default'
    if selector.startswith('builtin:'):return get(selector[8:])['name']
    name=selector[6:] if selector.startswith('asset:') else selector
    asset_desc=(definition or {}).get('assets',{}).get(name,{})
    for entry in _catalog().values():
        if entry['sha256']==asset_desc.get('sha256'):return entry['name']
    return 'Face font: '+name


def style(selector,definition=None):
    if selector.startswith('builtin:'):return get(selector[8:])['render_style']
    if selector.startswith('asset:'):
        description=(definition or {}).get('assets',{}).get(selector[6:],{})
        for entry in _catalog().values():
            if entry['sha256']==description.get('sha256'):return entry['render_style']
    return 'file-default'
