"""Local gallery organization, independent of portable Face content and panel state."""
import json
from pathlib import Path

from lumi.storage import ConfigError, Store

CONFIG_FILE = Path.home()/'.config/lumi/gallery.json'
MAX_FACES = 500


def _identifier(value):
    if not isinstance(value, str) or not 1 <= len(value) <= 128 or not value.isprintable() or not value.startswith(('builtin:', 'user:')):
        raise ConfigError('Choose a valid gallery Face identifier.')
    return value


def normalize_tags(tags):
    if not isinstance(tags, list) or len(tags) > 8:raise ConfigError('Use at most eight tags.')
    normalized = []
    for tag in tags:
        if not isinstance(tag, str):raise ConfigError('Tags must be text.')
        tag = tag.strip().casefold()
        if not tag:continue
        if len(tag) > 24 or not tag.isprintable() or ',' in tag:raise ConfigError('Tags need 1–24 printable characters without commas.')
        if tag not in normalized:normalized.append(tag)
    return normalized


def _normalize(value):
    if not isinstance(value, dict):raise ConfigError('Invalid gallery organization.')
    favorites, tags = value.get('favorites', []), value.get('tags', {})
    if not isinstance(favorites, list) or len(favorites)>MAX_FACES or not isinstance(tags, dict) or len(tags)>MAX_FACES:
        raise ConfigError('Gallery organization supports at most 500 Faces.')
    result = {**value, 'schema_version':1, 'favorites':list(dict.fromkeys(_identifier(key) for key in favorites)),
              'tags':{_identifier(key):normalize_tags(labels) for key, labels in tags.items()}}
    if len(json.dumps(result).encode())>256*1024:raise ConfigError('Gallery organization exceeds its storage budget.')
    return result


def _store():return Store(CONFIG_FILE, _normalize, lambda:_normalize({}))
def load():return _store().read()


def set_favorite(face_id, enabled):
    _identifier(face_id)
    if type(enabled) is not bool:raise ConfigError('Favorite must be a boolean.')
    def update(value):
        favorites = [key for key in value['favorites'] if key != face_id]
        if enabled:favorites.append(face_id)
        return {**value, 'favorites':favorites}
    return _store().update(update)


def set_tags(face_id, labels):
    _identifier(face_id); labels = normalize_tags(labels)
    def update(value):
        tags = dict(value['tags'])
        if labels:tags[face_id] = labels
        else:tags.pop(face_id, None)
        return {**value, 'tags':tags}
    return _store().update(update)
