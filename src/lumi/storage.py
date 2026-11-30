"""Atomic, locked settings with bounded backups and conservative schema guards."""
from __future__ import annotations

from contextlib import contextmanager
from collections import OrderedDict
import fcntl
import json
import os
from pathlib import Path
import tempfile
import threading

from lumi.log import logger

SCHEMA_VERSION = 1
_WARNINGS = OrderedDict()
_WARNING_LOCK = threading.Lock()


def _reject_constant(value):
    raise ConfigError(f"Non-finite JSON value: {value}")


class ConfigError(ValueError):
    pass


class UnsupportedSchema(ConfigError):
    pass


class PersistenceError(ConfigError):
    """A settings failure must not be interpreted as a serial link failure."""
    pass


def _warning(path, message):
    with _WARNING_LOCK:
        if _WARNINGS.get(path) == message:
            return
        _WARNINGS[path] = message
        _WARNINGS.move_to_end(path)
        if len(_WARNINGS) > 128:
            _WARNINGS.popitem(last=False)
    logger.warning(message)


def check_schema(value):
    if not isinstance(value, dict):
        return
    version = value.get("schema_version", 0)
    if type(version) is not int or version < 0:
        raise ConfigError("Invalid settings schema version.")
    if version > SCHEMA_VERSION:
        raise UnsupportedSchema(f"Settings schema {version} requires a newer Lumi; this version supports "
                                f"up to {SCHEMA_VERSION}. The file has been left unchanged.")


def atomic_bytes(path, data):
    """Flush a complete replacement before selecting it; never truncate live data."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=f".{path.name}-", suffix=".tmp", delete=False) as stream:
        temporary = Path(stream.name)
        try:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
            os.replace(temporary, path)
            directory = os.open(str(path.parent), os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(directory)
            finally:
                os.close(directory)
        finally:
            temporary.unlink(missing_ok=True)


class Store:
    """Readers never repair files silently; writers preserve one bad-file sample.

    ``normalize`` validates parsed data and returns a canonical value. Legacy
    integers/lists stay in their original on-disk format for older app versions.
    """
    def __init__(self, path, normalize, default, plain_integer=False):
        self.path = Path(path).resolve()  # Preserve config symlinks and share locks across aliases.
        self.backup = self.path.with_name(self.path.name + ".bak")
        self.corrupt = self.path.with_name(self.path.name + ".corrupt")
        self.normalize, self.default = normalize, default
        self.plain_integer = plain_integer

    @contextmanager
    def _lock(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        with self.path.with_name(self.path.name + ".lock").open("a+") as stream:
            fcntl.flock(stream, fcntl.LOCK_EX)
            yield

    @contextmanager
    def _transaction(self):
        try:
            with self._lock():
                yield
        except OSError as exc:
            raise PersistenceError(f"Could not complete settings save for {self.path}: {exc}") from exc

    def _read_one(self, path):
        data = path.read_bytes()
        try:
            text = data.decode("utf-8")
            try:
                value = json.loads(text, parse_constant=_reject_constant)
            except json.JSONDecodeError:
                if not self.plain_integer:
                    raise
                value = int(text.strip())
            check_schema(value)
            return self.normalize(value), data
        except UnsupportedSchema as exc:
            raise UnsupportedSchema(f"{path}: {exc}") from exc
        except (ValueError, TypeError, UnicodeError, OverflowError) as exc:
            raise ConfigError(f"Invalid settings in {path}: {exc}") from exc

    def _read(self):
        try:
            value = self._read_one(self.path)[0]
            with _WARNING_LOCK:
                _WARNINGS.pop(self.path, None)
            return value
        except FileNotFoundError:
            # Deleting a file intentionally resets it; do not resurrect backup state.
            return self.default()
        except UnsupportedSchema:
            raise
        except (OSError, ConfigError) as exc:
            try:
                value = self._read_one(self.backup)[0]
                _warning(self.path, f"{exc}; using backup {self.backup}. Original file is unchanged.")
                return value
            except UnsupportedSchema:
                raise
            except (OSError, ConfigError):
                _warning(self.path, f"{exc}; no valid backup. Using defaults without overwriting {self.path}.")
                return self.default()

    def read(self, create=False):
        if create and not self.path.exists():
            with self._transaction():
                if not self.path.exists():
                    self._write(self.default())
        return self._read()

    def _encode(self, value):
        check_schema(value)
        value = self.normalize(value)
        return (str(value) + "\n").encode() if self.plain_integer else (
            json.dumps(value, indent=2, sort_keys=True, allow_nan=False) + "\n").encode()

    def _write(self, value, reset_backup=False):
        encoded = self._encode(value)
        backup_valid = False
        try:
            self._read_one(self.backup)
            backup_valid = True
        except UnsupportedSchema:
            raise
        except (FileNotFoundError, ConfigError):
            pass
        current = None
        try:
            _, current = self._read_one(self.path)
        except FileNotFoundError:
            pass
        except UnsupportedSchema:
            raise
        except ConfigError:
            # Verify backup schema too before replacing an unreadable primary.
            self._read()
            current = self.path.read_bytes()
            atomic_bytes(self.corrupt, current)
            current = None
        if current == encoded and not reset_backup:
            return
        if reset_backup:
            # Clears must not resurrect deleted playback/history from a backup.
            atomic_bytes(self.backup, encoded)
        elif current is not None:
            atomic_bytes(self.backup, current)
        elif not backup_valid:
            atomic_bytes(self.backup, encoded)
        atomic_bytes(self.path, encoded)

    def write(self, value, reset_backup=False):
        with self._transaction():
            self._write(value, reset_backup)

    def update(self, change):
        """Lock read/modify/write across processes to prevent lost updates."""
        with self._transaction():
            value = change(self._read())
            self._write(value)
            return self.normalize(value)
