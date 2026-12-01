"""Bounded portable asset manifests, content storage, and bundle I/O."""
from io import BytesIO
from contextlib import contextmanager
from pathlib import Path, PurePosixPath
import hashlib
import json
import os
import re
import stat
import struct
import subprocess
import sys
import tempfile
import zipfile

from PIL import Image, ImageFont

from lumi.cache import ByteCache
from lumi.storage import ConfigError, atomic_bytes

ASSET_DIR = Path.home() / ".local/share/lumi/face-assets"
PACKAGED_IMAGES = Path(__file__).with_name("face_data") / "artwork"
MAX_MANIFEST = 256 * 1024
MAX_BUNDLE = 32 * 1024 * 1024
MAX_ASSETS = 16
MAX_IMAGE = 16 * 1024 * 1024
MAX_FONT = 2 * 1024 * 1024
_VERIFIED = ByteCache(max_entries=128, max_bytes=1024 * 1024)
_SLUG = re.compile(r"[a-z0-9][a-z0-9-]{0,47}\Z")
_SHA = re.compile(r"[0-9a-f]{64}\Z")


class FaceError(ConfigError):
    pass


def validate_manifest(value):
    if not isinstance(value, dict) or len(value) > MAX_ASSETS:
        raise FaceError("A Face can bundle at most 16 assets.")
    total = 0
    for name, asset in value.items():
        if not isinstance(name, str) or not _SLUG.fullmatch(name) or not isinstance(asset, dict):
            raise FaceError("Asset IDs must be lowercase slugs.")
        if set(asset) - {"path", "kind", "sha256", "bytes", "author", "license", "notice"}:
            raise FaceError("Unsupported asset manifest fields.")
        kind, path = asset.get("kind"), asset.get("path")
        extensions = {"image": {".png", ".jpg", ".jpeg", ".webp"}, "font": {".ttf", ".otf"}}
        if not isinstance(kind, str) or kind not in extensions or not isinstance(path, str):
            raise FaceError("Assets support static images and TTF/OTF fonts.")
        suffix = PurePosixPath(path).suffix
        if suffix not in extensions[kind] or path != f"assets/{name}{suffix}":
            raise FaceError("Asset paths must be canonical assets/ID.extension paths.")
        if not isinstance(asset.get("sha256"), str) or not _SHA.fullmatch(asset["sha256"]):
            raise FaceError("Assets require a SHA-256 digest.")
        size = asset.get("bytes")
        if type(size) is not int or not 1 <= size <= (MAX_FONT if kind == "font" else MAX_IMAGE):
            raise FaceError("Asset exceeds its image/font byte limit.")
        total += size
        for field in ("author", "license"):
            text = asset.get(field)
            if not isinstance(text, str) or not 0 < len(text) <= 80 or not text.isprintable():
                raise FaceError("Each asset needs printable author/license metadata.")
        notice = asset.get("notice", "")
        if not isinstance(notice, str) or len(notice) > 8192 or any(ord(char) < 32 and char not in "\n\t" for char in notice):
            raise FaceError("Asset notices must be bounded text.")
    if total > MAX_BUNDLE:
        raise FaceError("Combined assets exceed 32 MiB.")
    return value


def inspect_bytes(data, kind):
    if kind == "font":
        if len(data) > MAX_FONT:
            raise FaceError("Font exceeds 2 MiB.")
        font = ImageFont.truetype(BytesIO(data), 16)
        font.getmask("Lumi 0123456789 CPU °C")
        return {"kind": kind, "family": str(font.getname()[0])[:80]}
    if len(data) > MAX_IMAGE:
        raise FaceError("Image exceeds 16 MiB.")
    with Image.open(BytesIO(data)) as image:
        if image.format not in ("PNG", "JPEG", "WEBP") or getattr(image, "n_frames", 1) != 1:
            raise FaceError("Images must be static PNG/JPEG/WebP.")
        if min(image.size) < 1 or max(image.size) > 4096 or image.width * image.height > 4 * 1024 * 1024:
            raise FaceError("Image dimensions exceed 4096 pixels or four million pixels.")
        image.load()
        image.convert("RGBA").close()
        return {"kind": "image", "width": image.width, "height": image.height}


def inspect_batch(blobs, manifest):
    if not manifest:
        return {}
    with tempfile.TemporaryDirectory(prefix="lumi-assets-") as directory:
        directory = Path(directory)
        request = {}
        for name, asset in manifest.items():
            data = blobs[name]
            if len(data) != asset["bytes"] or hashlib.sha256(data).hexdigest() != asset["sha256"]:
                raise FaceError(f"Asset checksum/size mismatch: {name}")
            path = directory / asset["sha256"]
            path.write_bytes(data)
            request[name] = {"path": str(path), "kind": asset["kind"]}
        source, result = directory / "request.json", directory / "result.json"
        source.write_text(json.dumps(request))
        environment = dict(os.environ, OPENBLAS_NUM_THREADS="1", OMP_NUM_THREADS="1", MKL_NUM_THREADS="1", PYTHONDONTWRITEBYTECODE="1")
        try:
            process = subprocess.run([sys.executable, "-m", "lumi.asset_check", str(source), str(result)],
                cwd=directory, env=environment, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL, timeout=10, check=False)
            if not result.is_file() or result.stat().st_size > 65536:
                raise FaceError("Asset decoder did not produce a bounded result.")
            response = json.loads(result.read_text())
            if process.returncode or "error" in response:
                raise FaceError("Asset decoding failed: " + response.get("error", "decoder exited"))
            if set(response) != set(manifest):
                raise FaceError("Asset decoder result does not match the manifest.")
            return response
        except (OSError, ValueError, subprocess.TimeoutExpired) as exc:
            if isinstance(exc, FaceError):
                raise
            raise FaceError(f"Asset decoding failed ({type(exc).__name__}).") from exc


def install(blobs, manifest, inspected=None, root=None):
    inspected = inspect_batch(blobs, manifest) if inspected is None else inspected
    root = ASSET_DIR if root is None else Path(root)
    for name, asset in manifest.items():
        path = root / asset["sha256"]
        atomic_bytes(path, blobs[name])
        record = {"schema_version": 1, "sha256": asset["sha256"], "bytes": asset["bytes"], **inspected[name]}
        atomic_bytes(path.with_suffix(".json"), json.dumps(record).encode())


@contextmanager
def staged(blobs, manifest, inspected):
    with tempfile.TemporaryDirectory(prefix="lumi-face-stage-") as directory:
        install(blobs, manifest, inspected, root=directory)
        yield Path(directory)


def packaged_image(asset):
    """Resolve checksum-addressed, original package artwork without disk writes."""
    digest = asset.get("sha256", "")
    if asset.get("kind") != "image" or not isinstance(digest, str) or not _SHA.fullmatch(digest):
        return None
    path = PACKAGED_IMAGES / (digest + ".png")
    if not path.exists() and not path.is_symlink():
        return None
    if path.is_symlink() or not path.is_file():
        raise FaceError("Packaged artwork changed; reinstall Lumi to repair it.")
    info = path.stat()
    key = (str(path), digest, asset["bytes"], info.st_mtime_ns, info.st_size, info.st_ino)
    if _VERIFIED.get(key) is None:
        if info.st_size != asset["bytes"] or info.st_size > MAX_IMAGE:
            raise FaceError("Packaged artwork size changed; reinstall Lumi to repair it.")
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != digest:
            raise FaceError("Packaged artwork checksum changed; reinstall Lumi to repair it.")
        inspect_bytes(data, "image")
        _VERIFIED.put(key, True, 256)
    return path


def materialize_images(definition):
    """Keep accepted package artwork across future catalog changes."""
    for name, asset in definition.get("assets", {}).items():
        source = packaged_image(asset)
        if source is None:
            continue
        destination = ASSET_DIR / asset["sha256"]
        if destination.exists() or destination.is_symlink():
            resolve(asset)  # Reject corrupt stored copies instead of hiding damage.
            continue
        data = source.read_bytes()
        install({name: data}, {name: asset}, inspected={name: inspect_bytes(data, "image")})


def resolve(asset, root=None):
    path = (ASSET_DIR if root is None else Path(root)) / asset["sha256"]
    if root is None and not path.exists() and not path.is_symlink():
        from lumi.font_catalog import packaged_path
        packaged = packaged_path(asset)
        if packaged is not None:
            return packaged
        packaged = packaged_image(asset)
        if packaged is not None:
            return packaged
    if path.is_symlink() or not path.is_file():
        raise FaceError("A bundled asset is missing; import the original .lumiface again.")
    info = path.stat()
    key = (str(path), asset["sha256"], asset["kind"], asset["bytes"], info.st_mtime_ns, info.st_size, info.st_ino)
    if _VERIFIED.get(key) is not None:
        return path
    if info.st_size != asset["bytes"]:
        raise FaceError("Bundled asset size changed; import the original .lumiface again.")
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != asset["sha256"]:
        raise FaceError("Bundled asset checksum changed; import the original .lumiface again.")
    record_path = path.with_suffix(".json")
    try:
        if record_path.is_symlink() or record_path.stat().st_size > 65536:
            raise ValueError("Invalid asset validation record")
        record = json.loads(record_path.read_text())
        valid = record.get("schema_version") == 1 and record.get("sha256") == asset["sha256"] and record.get("kind") == asset["kind"] and record.get("bytes") == len(data)
    except (OSError, ValueError, AttributeError):
        valid = False
    if not valid:
        inspected = inspect_batch({"asset": data}, {"asset": asset})["asset"]
        atomic_bytes(record_path, json.dumps({"schema_version": 1, "sha256": asset["sha256"], "bytes": len(data), **inspected}).encode())
    _VERIFIED.put(key, True, 256)
    return path


def _zip_preflight(path):
    size = path.stat().st_size
    if size > MAX_BUNDLE or size < 22:
        raise FaceError("Bundles must fit 32 MiB.")
    with path.open("rb") as stream:
        stream.seek(-min(size, 42), 2)
        tail = stream.read(42)
    signature, disk, directory_disk, disk_entries, entries, directory_size, offset, comment = struct.unpack("<4s4H2LH", tail[-22:])
    if (signature != b"PK\x05\x06" or disk or directory_disk or comment or disk_entries != entries
            or entries > MAX_ASSETS + 2 or directory_size > 65536 or offset + directory_size > size
            or tail[:-22].endswith(b"PK\x06\x07") or tail[:4] == b"PK\x06\x07"):
        raise FaceError("Unsupported or oversized bundle directory; use a plain single-disk ZIP without comments/ZIP64.")


def read_bundle(path, validate):
    try:
        _zip_preflight(path)
        with zipfile.ZipFile(path) as archive:
            infos = archive.infolist()
            names = [info.filename for info in infos]
            if len(names) != len(set(names)) or len(names) > MAX_ASSETS + 2:
                raise FaceError("Duplicate or excessive bundle members.")
            for info in infos:
                if (info.is_dir() or stat.S_ISLNK(info.external_attr >> 16) or info.flag_bits & 1
                        or info.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED)
                        or len(info.extra) > 4096 or info.comment):
                    raise FaceError("Unsupported bundle member type.")
            manifest_info = archive.getinfo("face.json")
            if manifest_info.file_size > MAX_MANIFEST:
                raise FaceError("Face manifest exceeds 256 KiB.")
            definition = validate(json.loads(archive.read("face.json")))
            assets = validate_manifest(definition.get("assets", {}))
            expected = {"face.json"} | {asset["path"] for asset in assets.values()}
            if "preview.png" in names:
                expected.add("preview.png")
                preview = archive.getinfo("preview.png")
                if preview.file_size > 1024 * 1024:
                    raise FaceError("Bundle preview is oversized.")
            if set(names) != expected or sum(info.file_size for info in infos) > MAX_BUNDLE:
                raise FaceError("Bundle members do not match the asset manifest or exceed its budget.")
            blobs = {}
            for name, asset in assets.items():
                if archive.getinfo(asset["path"]).file_size != asset["bytes"]:
                    raise FaceError("Bundle asset size does not match its manifest.")
                with archive.open(asset["path"]) as stream:
                    blobs[name] = stream.read(asset["bytes"] + 1)
                if len(blobs[name]) != asset["bytes"] or hashlib.sha256(blobs[name]).hexdigest() != asset["sha256"]:
                    raise FaceError("Bundle asset checksum mismatch.")
            return definition, blobs
    except (OSError, ValueError, KeyError, zipfile.BadZipFile, RuntimeError, NotImplementedError, struct.error, RecursionError) as exc:
        if isinstance(exc, FaceError):
            raise
        raise FaceError(f"Invalid Face bundle: {exc}") from exc


def write_bundle(definition, path, preview=None):
    output = BytesIO()
    with zipfile.ZipFile(output, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("face.json", json.dumps(definition, indent=2).encode())
        for asset in definition.get("assets", {}).values():
            archive.writestr(asset["path"], resolve(asset).read_bytes())
        if preview is not None:
            archive.writestr("preview.png", preview)
    if output.tell() > MAX_BUNDLE:
        raise FaceError("Exported bundle exceeds 32 MiB.")
    atomic_bytes(Path(path).resolve(), output.getvalue())
