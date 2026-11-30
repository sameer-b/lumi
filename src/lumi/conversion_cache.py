"""Content-addressed conversion outputs with serialized leases and bounded LRU."""
from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import tempfile

from lumi.storage import atomic_bytes

CACHE_DIR = Path.home() / ".cache/lumi/conversions/v1"
MAX_BYTES = 512 * 1024 * 1024
MAX_ENTRIES = 128
OWNED = re.compile(r"[0-9a-f]{64}\.(mp4|png)\Z")


def digest(path):
    value = hashlib.sha256()
    with Path(path).open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()


@contextmanager
def locked():
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    with (CACHE_DIR / ".lock").open("a+") as stream:
        fcntl.flock(stream, fcntl.LOCK_EX)
        yield


def _entries():
    entries = []
    for path in CACHE_DIR.glob("*"):
        if OWNED.fullmatch(path.name) and not path.is_symlink():
            try:
                if path.is_file():
                    info = path.stat()
                    entries.append((info.st_mtime_ns, path, info.st_size))
            except FileNotFoundError:
                pass
    return entries


def _remove(path):
    path.unlink(missing_ok=True)
    path.with_suffix(".json").unlink(missing_ok=True)


def _prune(protected=None):
    entries = sorted(_entries())
    total, count = sum(item[2] for item in entries), len(entries)
    for _, path, size in entries:
        if total <= MAX_BYTES and count <= MAX_ENTRIES:
            break
        if path != protected:
            _remove(path)
            total -= size
            count -= 1


def _cleanup_temporary():
    for path in CACHE_DIR.iterdir():
        temporary = path.name.startswith(".lumi-convert-") or re.fullmatch(r"\.[0-9a-f]{64}\.json-.+\.tmp", path.name)
        orphan = re.fullmatch(r"[0-9a-f]{64}\.json", path.name) and not any(
            path.with_suffix(suffix).is_file() for suffix in (".mp4", ".png"))
        if (temporary or orphan) and (path.is_file() or path.is_symlink()):
            path.unlink()


def info():
    entries = _entries()
    return {"directory": str(CACHE_DIR), "entries": len(entries), "bytes": sum(item[2] for item in entries),
            "max_entries": MAX_ENTRIES, "max_bytes": MAX_BYTES}


def clear():
    with locked():
        for _, path, _ in _entries():
            _remove(path)
        _cleanup_temporary()


def _valid(path):
    metadata = path.with_suffix(".json")
    if path.is_symlink() or metadata.is_symlink():
        return False
    try:
        size = path.stat().st_size
        if not 0 < size <= MAX_BYTES:
            return False
        with metadata.open("rb") as stream:
            record = json.loads(stream.read(4097))
        return record == {"schema_version": 1, "size": size, "sha256": digest(path)}
    except (OSError, ValueError, TypeError):
        return False


@contextmanager
def prepared(source, recipe, suffix, build):
    """Keep an output leased until its consumer finishes; publish only success."""
    if suffix not in (".mp4", ".png"):
        raise ValueError("Unsupported conversion output type.")
    source = Path(source).resolve()
    with locked():
        _cleanup_temporary()
        _prune()
        fingerprint = digest(source)
        key = hashlib.sha256(json.dumps([1, fingerprint, source.suffix.lower(), suffix, recipe],
                                      sort_keys=True, allow_nan=False).encode()).hexdigest()
        output = CACHE_DIR / (key + suffix)
        if not _valid(output):
            with tempfile.NamedTemporaryFile(prefix=".lumi-convert-", suffix=suffix, dir=CACHE_DIR, delete=False) as stream:
                temporary = Path(stream.name)
            published = False
            try:
                build(source, temporary)
                size = temporary.stat().st_size
                if not 0 < size <= MAX_BYTES:
                    raise ValueError("Prepared media must be nonempty and fit the 512 MiB conversion cache.")
                if digest(source) != fingerprint:
                    raise ValueError("Source changed during conversion; retry with a completed file.")
                record = {"schema_version": 1, "size": size, "sha256": digest(temporary)}
                with temporary.open("rb") as stream:
                    os.fsync(stream.fileno())
                os.replace(temporary, output)
                atomic_bytes(output.with_suffix(".json"), json.dumps(record).encode())
                published = True
            finally:
                temporary.unlink(missing_ok=True)
                if not published:
                    _prune()
        os.utime(output, None)
        _prune(protected=output)
        yield output
