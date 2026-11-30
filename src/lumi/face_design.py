"""Finite, declarative authoring conveniences; no expressions or executable code."""
from copy import deepcopy
import math
import re

from lumi.face_assets import FaceError

_NAME = re.compile(r'[a-z][a-z0-9-]{0,31}\Z')
_COLOR = re.compile(r'#[0-9a-fA-F]{6}\Z')
_TOKEN = re.compile(r'\$\{([a-z][a-z0-9-]{0,31})\}')


def _mapping(document, key, limit):
    value = document.get(key, {})
    if not isinstance(value, dict) or len(value) > limit or any(not isinstance(k, str) or not _NAME.fullmatch(k) for k in value):
        raise FaceError(f'{key} must contain at most {limit} short named entries.')
    return value


def expand(document):
    """Return concrete widgets while leaving authoring data intact in the source."""
    palette = _mapping(document, 'palette', 16)
    variables = _mapping(document, 'variables', 16)
    groups = _mapping(document, 'groups', 8)
    for value in palette.values():
        if not isinstance(value, str) or not _COLOR.fullmatch(value):
            raise FaceError('Palette entries must be #RRGGBB colors.')
    for value in variables.values():
        if isinstance(value, str):
            if not 1 <= len(value) <= 80 or not value.isprintable():
                raise FaceError('Text variables must contain 1–80 printable characters.')
        elif type(value) not in (int, float) or abs(value) > 1000000 or not math.isfinite(value):
            raise FaceError('Variables must be bounded strings or finite numbers.')
    for members in groups.values():
        if not isinstance(members, list) or not 1 <= len(members) <= 32 or any(not isinstance(w, dict) or w.get('type') == 'group' for w in members):
            raise FaceError('Groups need 1–32 widgets and cannot contain other groups.')

    def reference(text):
        def substitute(match):
            name = match.group(1)
            if name not in variables:
                raise FaceError(f'Unknown variable: {name}')
            return str(variables[name])
        return _TOKEN.sub(substitute, text)

    def resolve(value):
        if isinstance(value, list):
            return [resolve(item) for item in value]
        if isinstance(value, dict):
            return {key: resolve(item) for key, item in value.items()}
        if isinstance(value, str):
            if value.startswith('$palette.'):
                name = value[len('$palette.'):]
                if name not in palette:
                    raise FaceError(f'Unknown palette color: {name}')
                return palette[name]
            if value.startswith('$variable.'):
                name = value[len('$variable.'):]
                if name not in variables:
                    raise FaceError(f'Unknown variable: {name}')
                return variables[name]
            return reference(value)
        return value

    layout = document.get('layout')
    if not isinstance(layout, dict) or not isinstance(layout.get('widgets'), list):
        raise FaceError('A layout needs a widget list.')
    if len(layout['widgets']) > 32:
        raise FaceError('A layout supports at most 32 widget instances.')
    result = []
    for source in layout['widgets']:
        if not isinstance(source, dict):
            raise FaceError('Widgets must be objects.')
        if source.get('type') == 'group':
            if set(source) - {'type', 'group', 'offset'}:
                raise FaceError('Unsupported group instance fields.')
            name = source.get('group')
            if not isinstance(name, str) or name not in groups:
                raise FaceError('Unknown reusable group.')
            offset = resolve(source.get('offset', [0, 0]))
            if not isinstance(offset, list) or len(offset) != 2 or any(type(v) is not int or abs(v) > 480 for v in offset):
                raise FaceError('Group offsets must be two integer panel coordinates.')
            members = groups[name]
        else:
            offset, members = [0, 0], [source]
        for member in members:
            if len(result) >= 32:
                raise FaceError('Expanded layout exceeds 32 widgets.')
            widget = resolve(deepcopy(member))
            field = 'pos' if widget.get('type') in ('text', 'image') else 'rect'
            coords = widget.get(field)
            if isinstance(coords, list) and len(coords) >= 2 and all(type(v) is int for v in coords[:2]):
                widget[field] = [coords[0] + offset[0], coords[1] + offset[1], *coords[2:]]
            result.append(widget)
    # Validate unused groups too: they may be inserted later by an editor.
    for members in groups.values():
        for member in members:
            resolve(member)
    return result
