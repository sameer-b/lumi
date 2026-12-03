"""Portable overlay faces: bounded declarative JSON, without executable assets."""
from __future__ import annotations

from copy import deepcopy
from contextlib import contextmanager
from datetime import datetime
import fcntl
import hashlib
import json
from pathlib import Path
import re
import zipfile
from string import Formatter

from PIL import Image, ImageDraw

from lumi.layouts import Layout
from lumi import defaults, face_assets
from lumi.face_assets import FaceError
from lumi.cache import ByteCache
from lumi.log import logger
from lumi.sensors import Sample
from lumi.storage import ConfigError, UnsupportedSchema, atomic_bytes
from lumi.widgets import DrawContext
from lumi.widgets.fonts import FontResolver

SCHEMA_VERSION = 7
MAX_BYTES = face_assets.MAX_MANIFEST
MASK_BUDGET = 350
BUILTIN_DIR = Path(__file__).with_name("face_data")
USER_DIR = Path.home() / ".config/lumi/faces"
DEFAULT_FACE_ID = defaults.FACE_ID
SLUG = re.compile(r"[a-z0-9][a-z0-9-]{0,47}\Z")
BACKGROUND_DEFAULTS = {"backing_enabled": False, "backing_color": "#0C0E16", "backing_opacity": 100}
# Accepted only to migrate rc3 settings/bundles; never exported or rendered full-panel.
_RETIRED_BACKGROUNDS = {"background_color", "background_opacity"}
FONT_OPTIONS = {"font_family", "font_style"}
BACKING_SHAPE = {'backing_shape_enabled': True, 'backing_padding': 6, 'backing_radius': 12,
                 'backing_border_color': '#FFFFFF', 'backing_border_width': 0}
CONTROL_OPTIONS = set(BACKING_SHAPE) | {'update_interval'}
COLOR = re.compile(r"#[0-9a-fA-F]{6}\Z")
ROLES = {"clock.time", "clock.date", "cpu.freq", "cpu.temp", "gpu.temp", "cpu.load", "mem.load", "mem.used"}
_FONTS = FontResolver()
_PREVIEWS = ByteCache()


def _fields(value, allowed, label):
    if not isinstance(value, dict) or set(value) - set(allowed):
        raise FaceError(f"Invalid or unsupported {label} fields.")


def _text(value, label, limit, empty=False):
    if not isinstance(value, str) or len(value) > limit or (not empty and not value) or any(ord(c) < 32 for c in value):
        raise FaceError(f"{label} must be printable text, at most {limit} characters.")


def _number(value, label, low, high, integer=True):
    valid_type = type(value) is int if integer else type(value) in (int, float)
    if not valid_type or not low <= value <= high:
        raise FaceError(f"{label} must be {'an integer' if integer else 'a number'} between {low} and {high}.")


def _color(value):
    if value != "$accent" and (not isinstance(value, str) or not COLOR.fullmatch(value)):
        raise FaceError("Colors must be #RRGGBB or $accent.")


def _coordinates(value, length, label):
    if not isinstance(value, list) or len(value) != length:
        raise FaceError(f"{label} needs {length} coordinates.")
    for coordinate in value:
        if type(coordinate) is not int or not 0 <= coordinate <= 480:
            raise FaceError(f"{label} coordinates must be integers in the 480-pixel panel.")
    if length == 4 and (value[2] < 1 or value[3] < 1 or value[0] + value[2] > 480 or value[1] + value[3] > 480):
        raise FaceError(f"{label} must fit within the panel.")


def normalize_options(definition, supplied=None):
    defaults = definition.get("defaults", {})
    basic = {"accent", "frequency_unit", "sources"}
    advanced = set(BACKGROUND_DEFAULTS)
    allowed_defaults = basic | (advanced | _RETIRED_BACKGROUNDS if definition.get("schema_version", 1) >= 4 else set())
    if definition.get("schema_version", 1) >= 5:
        allowed_defaults |= FONT_OPTIONS
    if definition.get("schema_version", 1) >= 6:
        allowed_defaults.add("time_format")
    if definition.get("schema_version", 1) >= 7:
        allowed_defaults |= CONTROL_OPTIONS
    _fields(defaults, allowed_defaults, "face defaults")
    supplied = {} if supplied is None else supplied
    _fields(supplied, basic | advanced | _RETIRED_BACKGROUNDS | FONT_OPTIONS | {"time_format"} | CONTROL_OPTIONS, "face options")
    result = {"accent": "#6FD8FF", "frequency_unit": "MHz", "sources": {}, **deepcopy(defaults), **deepcopy(supplied)}
    if 'update_interval' in result:
        _number(result['update_interval'], 'Refresh delay', 2, 60)
    if set(BACKING_SHAPE).intersection(result):
        result = {**BACKING_SHAPE, **result}
        if type(result['backing_shape_enabled']) is not bool:
            raise FaceError('Custom backing geometry must be a boolean.')
        for key, maximum in (('backing_padding', 64), ('backing_radius', 120), ('backing_border_width', 12)):
            _number(result[key], key, 0, maximum)
        if not isinstance(result['backing_border_color'], str) or not COLOR.fullmatch(result['backing_border_color']):
            raise FaceError('Border colors must be #RRGGBB colors.')
    if advanced.intersection(result):
        result = {**BACKGROUND_DEFAULTS, **result}
        if type(result["backing_enabled"]) is not bool:
            raise FaceError("Custom readout backing must be a boolean.")
        for field in ("backing_color",):
            if not isinstance(result[field], str) or not COLOR.fullmatch(result[field]):
                raise FaceError("Background colors must be #RRGGBB colors.")
        for field in ("backing_opacity",):
            _number(result[field], "Background opacity", 0, 100)
    if _RETIRED_BACKGROUNDS.intersection(result):
        color = result.pop("background_color", "#000000")
        opacity = result.pop("background_opacity", 0)
        if not isinstance(color, str) or not COLOR.fullmatch(color):
            raise FaceError("Background colors must be #RRGGBB colors.")
        _number(opacity, "Background opacity", 0, 100)
        if opacity and not result.get("backing_enabled", False):
            # Preserve a previously visible color, now behind text only.
            result.update(backing_enabled=True, backing_color=color, backing_opacity=opacity)
    if FONT_OPTIONS.intersection(result):
        from lumi import font_catalog
        selector = result.get("font_family", "face")
        if not isinstance(selector, str) or len(selector) > 80:
            raise FaceError("Choose a font from the font picker.")
        default_style = "file-default"
        if selector.startswith("builtin:"):
            try:
                default_style = font_catalog.get(selector[8:])["render_style"]
            except ConfigError as exc:
                raise FaceError(str(exc)) from exc
        elif selector.startswith("asset:"):
            if definition.get("assets", {}).get(selector[6:], {}).get("kind") != "font":
                raise FaceError("The selected font is not bundled with this Face.")
        elif selector != "face":
            raise FaceError("Choose a bundled or Face font from the picker.")
        style = result.get("font_style", default_style)
        if style not in ("file-default", "Regular"):
            raise FaceError("Unsupported font style.")
        result.update(font_family=selector, font_style=style)
    if not isinstance(result["accent"], str) or not COLOR.fullmatch(result["accent"]):
        raise FaceError("Accent must be a #RRGGBB color.")
    if result["frequency_unit"] not in ("MHz", "GHz"):
        raise FaceError("Frequency unit must be MHz or GHz.")
    if result.get("time_format", "24h") not in ("24h", "12h"):
        raise FaceError("Time format must be 12h (AM/PM) or 24h.")
    if not isinstance(result["sources"], dict) or set(result["sources"]) - (ROLES - {"clock.time", "clock.date"}):
        raise FaceError("Sensor sources must map known sensor roles to channel IDs.")
    for source in result["sources"].values():
        _text(source, "Sensor channel", 256)
    return result


def _format(value, role):
    _text(value, "Text format", 120)
    try:
        for _, field, spec, conversion in Formatter().parse(value):
            if field is None:
                continue
            if field not in {"value", "unit", "rate", "frequency"} or conversion:
                raise FaceError("Formats only support value, unit, rate, and frequency fields.")
            if field == "frequency" and (role != "cpu.freq" or spec):
                raise FaceError("{frequency} is only supported for CPU frequency.")
            if spec not in ("", ".0f", ".1f", ".2f", ".3f") or (field == "unit" and spec):
                raise FaceError("Unsupported text format precision.")
    except ValueError as exc:
        raise FaceError(f"Invalid text format: {exc}") from exc


def validate(document):
    if not isinstance(document, dict):
        raise FaceError("A face must be a JSON object.")
    version = document.get("schema_version")
    if type(version) is int and version > SCHEMA_VERSION:
        raise UnsupportedSchema(f"Face schema {version} requires a newer Lumi.")
    if type(version) is not int or version not in (1, 2, 3, 4, 5, 6, 7):
        raise FaceError("Face schema_version must be 1 through 7.")
    allowed = {"schema_version", "id", "name", "description", "author", "license", "version", "panel", "defaults", "layout"}
    if version >= 2:
        allowed.add("assets")
    if version >= 3:
        allowed.update({"palette", "variables", "groups"})
    _fields(document, allowed, "face")
    assets = face_assets.validate_manifest(document.get("assets", {})) if version >= 2 else {}
    if not isinstance(document.get("id"), str) or not SLUG.fullmatch(document["id"]):
        raise FaceError("Face id must be a short lowercase slug (letters, numbers, hyphens).")
    for field, limit in (("name", 64), ("author", 80), ("license", 80), ("version", 32)):
        _text(document.get(field), field, limit)
    _text(document.get("description", ""), "Description", 300, empty=True)
    if document.get("panel") != {"width": 480, "height": 480, "shape": "round"}:
        raise FaceError("Faces currently support the 480×480 round panel only.")
    options = normalize_options(document)
    layout = document.get("layout")
    _fields(layout, {"interval", "widgets"}, "layout")
    _number(layout.get("interval", 2), "Refresh interval", 2, 60, integer=False)
    widgets = layout.get("widgets")
    if version >= 3:
        from lumi.face_design import expand
        widgets = expand(document)
        for members in document.get("groups", {}).values():
            sample = deepcopy(document)
            sample["layout"]["widgets"] = members
            concrete = {key: value for key, value in sample.items() if key not in {"palette", "variables", "groups"}}
            concrete["schema_version"] = version if version >= 4 else 2
            concrete["layout"]["widgets"] = expand(sample)
            validate(concrete)
    if not isinstance(widgets, list) or not 1 <= len(widgets) <= 32:
        raise FaceError("A face needs 1–32 widgets.")
    for widget in widgets:
        if not isinstance(widget, dict):
            raise FaceError("Widgets must be objects.")
        kind = widget.get("type")
        if kind == "text":
            allowed = {"type", "text", "data", "format", "placeholder", "pos", "anchor", "size", "color", "plate"}
            if version >= 2:
                allowed.add("font")
            if version >= 5:
                allowed.add("font_style")
            if version >= 7:
                allowed.add('backing_override')
                if 'backing_override' in widget and type(widget['backing_override']) is not bool:
                    raise FaceError('Text background override must be a boolean.')
            _fields(widget, allowed, "text widget")
            if "font" in widget and (not isinstance(widget["font"], str) or assets.get(widget["font"], {}).get("kind") != "font"):
                raise FaceError("Text fonts must reference bundled font assets.")
            if "font_style" in widget and ("font" not in widget or widget["font_style"] not in ("file-default", "Regular")):
                raise FaceError("Font styles require a bundled font reference.")
            if ("text" in widget) == ("data" in widget):
                raise FaceError("Text needs either static text or a sensor role.")
            if "text" in widget:
                _text(widget["text"], "Static text", 80)
            elif not isinstance(widget["data"], str) or widget["data"] not in ROLES:
                raise FaceError("Unknown sensor role.")
            if "format" in widget:
                if "data" not in widget or widget["data"].startswith("clock."):
                    raise FaceError("Formats apply to numeric readings; clocks and static text are already formatted.")
                _format(widget["format"], widget.get("data"))
            if "placeholder" in widget:
                _text(widget["placeholder"], "Placeholder", 40)
            _coordinates(widget.get("pos"), 2, "Text position")
            _number(widget.get("size", 30), "Font size", 8, 96)
            if widget.get("anchor", "center") not in ("center", "n", "s", "e", "w", "nw", "ne", "sw", "se"):
                raise FaceError("Unknown text anchor.")
            _color(widget.get("color", "#FFFFFF"))
            plate = widget.get("plate", False)
            if isinstance(plate, dict):
                _fields(plate, {"color", "alpha", "pad", "radius"} | ({'border_color', 'border_width'} if version >= 7 else set()), "text backing")
                _color(plate.get("color", "#0C0E16"))
                for field, default, high in (("alpha", 255, 255), ("pad", 6, 64 if version >= 7 else 20), ("radius", 5, 120 if version >= 7 else 30)):
                    _number(plate.get(field, default), field, 0, high)
                if version >= 7:
                    _color(plate.get('border_color', '#FFFFFF'))
                    _number(plate.get('border_width', 0), 'Border thickness', 0, 12)
            elif type(plate) is not bool:
                raise FaceError("Text backing must be a boolean or an object.")
        elif kind == "image" and version >= 2:
            _fields(widget, {"type", "asset", "pos", "size", "anchor"}, "image widget")
            if not isinstance(widget.get("asset"), str) or assets.get(widget["asset"], {}).get("kind") != "image":
                raise FaceError("Images must reference bundled image assets.")
            _coordinates(widget.get("pos"), 2, "Image position")
            _coordinates(widget.get("size"), 2, "Image size")
            if min(widget["size"]) < 1 or widget.get("anchor", "center") not in ("center", "nw"):
                raise FaceError("Invalid image size or anchor.")
        elif kind in ("bar", "plate"):
            allowed = {"type", "rect", "radius", "data", "fg", "bg"} if kind == "bar" else {"type", "rect", "radius", "color", "alpha"}
            _fields(widget, allowed, f"{kind} widget")
            _coordinates(widget.get("rect"), 4, "Rectangle")
            _number(widget.get("radius", 0), "Radius", 0, 30)
            if kind == "bar":
                if not isinstance(widget.get("data"), str) or widget["data"] not in {"cpu.load", "mem.load"}:
                    raise FaceError("Bars support CPU or memory usage roles.")
                _color(widget.get("fg", "$accent"))
                if "bg" in widget:
                    _color(widget["bg"])
            else:
                _color(widget.get("color", "#0C0E16"))
                _number(widget.get("alpha", 255), "Opacity", 0, 255)
        else:
            raise FaceError("Unsupported Face widget; images/fonts require schema 2 bundled assets, and scripts/external paths are not supported.")
    result = deepcopy(document)
    result["defaults"] = options
    return result


def compile_layout(definition, options=None, asset_root=None):
    definition = validate(definition)
    options = normalize_options(definition, options)
    if definition["schema_version"] >= 3:
        from lumi.face_design import expand
        widgets = expand(definition)
    else:
        widgets = deepcopy(definition["layout"]["widgets"])
    assets = definition.get("assets", {})
    paths = {name: face_assets.resolve(asset, asset_root) for name, asset in assets.items()}
    for widget in widgets:
        if widget["type"] == "image":
            name = widget.pop("asset")
            asset = assets[name]
            widget.update(path=str(paths[name]),
                          sha256=asset["sha256"], required=True, alpha_composite=True)
        if "font" in widget:
            name = widget.pop("font")
            widget["font_asset"] = {"path": str(paths[name]), "sha256": assets[name]["sha256"], "bytes": assets[name]["bytes"],
                                   "style": widget.pop("font_style", "file-default")}
        elif widget["type"] == "text" and options.get("font_family", "face") != "face":
            from lumi import font_catalog
            selector = options["font_family"]
            if selector.startswith("builtin:"):
                description = font_catalog.asset(selector[8:])
                path = font_catalog.path(selector[8:])
            else:
                name = selector[6:]
                description, path = assets[name], paths[name]
            widget["font_asset"] = {"path": str(path), "sha256": description["sha256"], "bytes": description["bytes"],
                                   "style": options["font_style"]}
        for field in ("color", "fg", "bg"):
            if widget.get(field) == "$accent":
                widget[field] = options["accent"]
        if isinstance(widget.get("plate"), dict) and widget["plate"].get("color") == "$accent":
            widget["plate"]["color"] = options["accent"]
        if widget["type"] == "text" and options.get("backing_enabled", False) and not widget.get('backing_override', False):
            # Retain the author's geometry, including zero padding/radius.
            plate = dict(widget["plate"]) if isinstance(widget.get("plate"), dict) else {}
            plate.update(color=options["backing_color"], alpha=round(options["backing_opacity"] * 255 / 100))
            if options.get('backing_shape_enabled', False):
                plate.update(pad=options['backing_padding'], radius=options['backing_radius'],
                             border_color=options['backing_border_color'], border_width=options['backing_border_width'])
            widget["plate"] = plate
        if isinstance(widget.get('plate'), dict) and widget['plate'].get('border_color') == '$accent':
            widget['plate']['border_color'] = options['accent']
        role = widget.get("data")
        if role == "clock.time":
            widget["clock_format"] = options.get("time_format", "24h")
        if role in options["sources"]:
            widget["data"] = options["sources"][role]
            widget["fallback"] = role
        if role == "cpu.freq":
            widget["unit"] = options["frequency_unit"]
            expansion = "{value:.1f}{unit}" if options["frequency_unit"] == "GHz" else "{value:.0f}{unit}"
            parts = []
            for literal, field, spec, _ in Formatter().parse(widget.get("format", "{frequency}")):
                parts.append(literal.replace("{", "{{").replace("}", "}}"))
                if field == "frequency":
                    parts.append(expansion)
                elif field is not None:
                    parts.append("{" + field + (":" + spec if spec else "") + "}")
            widget["format"] = "".join(parts)
    return Layout.from_spec({"id": definition["id"], "label": definition["name"], "strict": definition["schema_version"] >= 2,
                             "interval": options.get('update_interval', definition["layout"].get("interval", 2)), "widgets": widgets})


def sample_metrics(extreme=False):
    values = {"cpu.freq": (5999 if extreme else 4250, "MHz", 0), "cpu.temp": (100 if extreme else 55, "°C", .55),
              "gpu.temp": (100 if extreme else 60, "°C", .6), "cpu.load": (100 if extreme else 42, "%", 1 if extreme else .42),
              "mem.load": (100 if extreme else 36, "%", 1 if extreme else .36), "mem.used": (128 if extreme else 12.5, "GB", .36)}
    metrics = {key: Sample(key, value=value, unit=unit, rate=rate) for key, (value, unit, rate) in values.items()}
    metrics["clock.time"] = Sample("clock.time", text="23:58" if extreme else "14:35")
    metrics["clock.date"] = Sample("clock.date", text="Nov 29")
    return metrics


def preview(definition, options=None, size=184, asset_root=None):
    _number(size, "Preview size", 32, 480)
    for asset in definition.get("assets", {}).values():
        face_assets.resolve(asset, asset_root)
    key = hashlib.sha256(json.dumps([definition, options, size], sort_keys=True, allow_nan=False).encode()).digest()
    cached = _PREVIEWS.get(key)
    if cached is not None:
        return cached.copy()
    layer = compile_layout(definition, options, asset_root).render(DrawContext(480, datetime(2026, 11, 29, 14, 35), sample_metrics(), _FONTS))
    image = Image.alpha_composite(Image.new("RGBA", (480, 480), (15, 15, 22, 255)), layer)
    mask = Image.new("L", (480, 480), 0)
    ImageDraw.Draw(mask).ellipse((2, 2, 477, 477), fill=255)
    image.putalpha(mask)
    image = image.resize((size, size), Image.Resampling.LANCZOS if hasattr(Image, "Resampling") else Image.LANCZOS)
    _PREVIEWS.put(key, image, size * size * 4 + len(key))
    return image.copy()


def check_budget(definition, options=None, asset_root=None):
    from lumi.overlay import encode_mask
    layout = compile_layout(definition, options, asset_root)
    for extreme in (False, True):
        frame = layout.render(DrawContext(480, datetime.now(), sample_metrics(extreme), _FONTS))
        if len(encode_mask(frame.tobytes("raw", "BGRA"), 480, 480)) // 5 > MASK_BUDGET:
            raise FaceError(f"Face is too complex for the panel's overlay mask (limit {MASK_BUDGET} runs). Simplify its widgets or backings.")


def read_definition(path):
    path = Path(path)
    if not path.is_file():
        raise FaceError("Select a regular JSON face file.")
    with path.open("rb") as stream:
        data = stream.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES:
        raise FaceError("Face files must be at most 256 KiB.")
    try:
        return validate(json.loads(data))
    except (ValueError, TypeError, UnicodeError, RecursionError) as exc:
        if isinstance(exc, ConfigError):
            raise
        raise FaceError(f"Invalid face JSON: {exc}") from exc


def catalog():
    result, errors = {}, []
    for namespace, directory in (("builtin", BUILTIN_DIR), ("user", USER_DIR)):
        for path in sorted(directory.glob("*.json")):
            try:
                definition = read_definition(path)
                key = f"{namespace}:{definition['id']}"
                if key in result:
                    raise FaceError(f"Duplicate face ID: {key}")
                result[key] = definition
            except (OSError, ConfigError) as exc:
                errors.append(f"{path.name}: {exc}")
                logger.warning("Skipping face %s: %s", path, exc)
    return result, errors


def get(face_id):
    if not isinstance(face_id, str):
        raise FaceError("A face ID is required.")
    found, _ = catalog()
    if face_id not in found:
        raise FaceError(f"Face is unavailable: {face_id}")
    return found[face_id]


@contextmanager
def _library_lock():
    USER_DIR.mkdir(parents=True, exist_ok=True)
    with (USER_DIR / ".library.lock").open("a+") as stream:
        fcntl.flock(stream, fcntl.LOCK_EX)
        yield


def _import_destination(definition):
    existing, _ = catalog()
    known = existing.get("user:" + definition["id"])
    if known is not None and known != definition:
        raise FaceError("A different face already uses this ID. Change the JSON id to import a separate face.")
    destination = USER_DIR / (definition["id"] + ".json")
    if destination.exists() and read_definition(destination) != definition:
        raise FaceError("A different face already uses this ID. Change the JSON id to import a separate face.")
    return destination


def _save_import(definition):
    destination = _import_destination(definition)
    _persist_definition(definition, destination)
    return "user:" + definition["id"]


def _persist_definition(definition, destination):
    from lumi import font_catalog
    data = (json.dumps(definition, indent=2, sort_keys=True) + "\n").encode()
    if len(data) > MAX_BYTES:
        raise FaceError("Saved Face exceeds its manifest budget.")
    font_catalog.materialize(definition)
    face_assets.materialize_images(definition)
    atomic_bytes(destination, data)


def replace_user(face_id, definition, expected):
    """Atomically replace an editor's original user Face, rejecting stale drafts."""
    if not isinstance(face_id, str) or not face_id.startswith("user:") or not SLUG.fullmatch(face_id[5:]):
        raise FaceError("Only user-created Faces can be overwritten; save a copy instead.")
    candidate = validate(definition)
    if candidate["id"] != face_id[5:]:
        raise FaceError("Saving in place cannot change the Face ID.")
    check_budget(candidate)
    with _library_lock():
        destination = USER_DIR / (candidate["id"] + ".json")
        if destination.is_symlink() or not destination.is_file():
            raise FaceError("The original Face is missing or moved; save a copy instead.")
        if read_definition(destination) != expected:
            raise FaceError("This Face changed since you opened it. Reopen it or save a copy to keep your edits.")
        _persist_definition(candidate, destination)
    return face_id


def import_face(path):
    path = Path(path)
    if not path.is_file():
        raise FaceError("Select a regular Face file.")
    if path.stat().st_size <= face_assets.MAX_BUNDLE and (path.suffix == ".lumiface" or zipfile.is_zipfile(path)):
        definition, blobs = face_assets.read_bundle(path, validate)
        assets = definition.get("assets", {})
        with _library_lock():
            _import_destination(definition)
            inspected = face_assets.inspect_batch(blobs, assets)
            with face_assets.staged(blobs, assets, inspected) as root:
                check_budget(definition, asset_root=root)
            face_assets.install(blobs, assets, inspected)
            return _save_import(definition)
    definition = with_options(read_definition(path))
    check_budget(definition)
    with _library_lock():
        return _save_import(definition)


def with_options(definition, options=None):
    definition = deepcopy(validate(definition))
    selected = normalize_options(definition, options)
    if CONTROL_OPTIONS.intersection(selected):
        definition['schema_version'] = max(7, definition['schema_version'])
    if "time_format" in selected:
        definition["schema_version"] = max(6, definition["schema_version"])
    if set(BACKGROUND_DEFAULTS).intersection(selected):
        definition["schema_version"] = max(4, definition["schema_version"])
    if FONT_OPTIONS.intersection(selected):
        definition["schema_version"] = max(5, definition["schema_version"])
        if selected["font_family"].startswith("builtin:"):
            from lumi import font_catalog
            name = font_catalog.attach(definition, selected["font_family"][8:])
            selected["font_family"] = "asset:" + name
    definition["defaults"] = selected
    return validate(definition)


def duplicate(face_id, name=None, options=None):
    definition = with_options(get(face_id), options)
    definition["name"] = name if name is not None else (definition["name"][:59] + " copy")
    prefix = definition["id"][:36] + "-copy"
    with _library_lock():
        existing, _ = catalog()
        slug, number = prefix, 2
        while "user:" + slug in existing or (USER_DIR / (slug + ".json")).exists():
            slug = prefix + "-" + str(number)
            number += 1
        definition["id"] = slug
        definition = validate(definition)
        check_budget(definition)
        return _save_import(definition)


def export_face(face_id, path, options=None):
    definition = with_options(get(face_id), options)
    if Path(path).suffix == ".lumiface":
        from io import BytesIO
        buffer = BytesIO()
        preview(definition).save(buffer, "PNG")
        face_assets.write_bundle(definition, path, buffer.getvalue())
        return
    if definition.get("assets"):
        raise FaceError("Faces with assets must be exported as .lumiface bundles.")
    atomic_bytes(Path(path).resolve(), (json.dumps(definition, indent=2, sort_keys=True) + "\n").encode())
