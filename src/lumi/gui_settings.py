"""Small, versioned desktop preferences independent of the device service."""
from pathlib import Path

from lumi.storage import ConfigError, SCHEMA_VERSION, Store

CONFIG_FILE = Path.home() / ".config/lumi/gui.json"


def _normalize(value):
    if not isinstance(value, dict) or type(value.get("setup_seen", False)) is not bool:
        raise ConfigError("Invalid desktop preferences.")
    return {**value, "schema_version": SCHEMA_VERSION, "setup_seen": value.get("setup_seen", False)}


def _store():
    return Store(CONFIG_FILE, _normalize, lambda: _normalize({}))


def setup_seen():
    return _store().read().get("setup_seen", False)


def finish_setup():
    _store().update(lambda value: {**value, "setup_seen": True})
