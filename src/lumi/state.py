"""Validated, atomic playback, brightness, and upload-history persistence."""
from pathlib import Path
from datetime import datetime, timezone
from typing import Optional

from lumi.defaults import BRIGHTNESS
from lumi.storage import ConfigError, SCHEMA_VERSION, Store

STATE_DIR = Path.home() / ".config" / "lumi"
STATE_FILE = STATE_DIR / "state.json"
BRIGHTNESS_FILE = STATE_DIR / "brightness"
UPLOADS_FILE = STATE_DIR / "uploads.json"
APPLICATION_FILE = STATE_DIR / "application.json"


def _application(value):
    if value is None:
        return None
    if not isinstance(value, dict) or value.get('kind') not in ('face', 'image', 'video', 'overlay'):
        raise ConfigError('Invalid last-application record.')
    if not isinstance(value.get('name'), str) or not 1 <= len(value['name']) <= 256 or not value['name'].isprintable():
        raise ConfigError('Application name must be bounded printable text.')
    if value.get('id') is not None and (not isinstance(value['id'], str) or len(value['id']) > 256 or not value['id'].isprintable()):
        raise ConfigError('Invalid application identifier.')
    try:
        moment = datetime.fromisoformat(value['applied_at'])
        if moment.tzinfo is None:
            raise ValueError('Timezone required')
    except (KeyError, TypeError, ValueError) as exc:
        raise ConfigError('Application time must include a timezone.') from exc
    return {**value, 'schema_version': SCHEMA_VERSION}


def save_application(kind, name, identifier=None):
    clean = ''.join(char if char.isprintable() else ' ' for char in str(name)).strip()[:256] or 'Untitled'
    Store(APPLICATION_FILE, _application, lambda: None).write({
        'kind': kind, 'name': clean, 'id': identifier,
        'applied_at': datetime.now(timezone.utc).isoformat(timespec='microseconds')})


def load_application():
    return Store(APPLICATION_FILE, _application, lambda: None).read()


def _playback(value):
    if value is None:
        return None
    if not isinstance(value, dict) or value.get("kind") not in ("image", "video"):
        raise ConfigError("Playback state must describe an image or video.")
    if not isinstance(value.get("path"), str) or not value["path"]:
        raise ConfigError("Playback state requires a local path.")
    if value.get("device_name") is not None and (not isinstance(value["device_name"], str) or not value["device_name"]):
        raise ConfigError("Stored-media name must be a nonempty string.")
    rotate = value.get("rotate", 0)
    if type(rotate) is not int or rotate not in (0, 90, 180, 270):
        raise ConfigError("Playback rotation must be 0, 90, 180, or 270.")
    return {**value, "schema_version": SCHEMA_VERSION, "rotate": rotate}


def _brightness(value):
    if type(value) is not int:
        raise ConfigError("Brightness must be an integer.")
    return max(0, min(100, value))


def _uploads(value):
    if not isinstance(value, list) or any(not isinstance(name, str) or not name for name in value):
        raise ConfigError("Upload history must be a list of nonempty file names.")
    return list(dict.fromkeys(value))


def _playback_store():
    return Store(STATE_FILE, _playback, lambda: None)


def _uploads_store():
    return Store(UPLOADS_FILE, _uploads, list)


def save_last(kind: str, path: str, device_name: Optional[str] = None,
              rotate: int = 0) -> None:
    _playback_store().write({"kind": kind, "path": str(path), "device_name": device_name, "rotate": rotate})


def load_last() -> Optional[dict]:
    return _playback_store().read()


def clear_last() -> None:
    # A persisted null is understood by old releases and survives backup recovery.
    _playback_store().write(None, reset_backup=True)


def load_brightness(default: int = BRIGHTNESS) -> int:
    return Store(BRIGHTNESS_FILE, _brightness, lambda: _brightness(default), plain_integer=True).read()


def save_brightness(level: int) -> None:
    Store(BRIGHTNESS_FILE, _brightness, lambda: BRIGHTNESS, plain_integer=True).write(level)


def log_upload(device_name: str) -> None:
    _uploads_store().update(lambda uploads: [*uploads, device_name])


def forget_upload(device_name: str) -> None:
    _uploads_store().update(lambda uploads: [name for name in uploads if name != device_name])


def clear_uploads() -> None:
    _uploads_store().write([], reset_backup=True)


def load_uploads() -> list:
    return _uploads_store().read()
