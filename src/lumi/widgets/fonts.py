"""TrueType font resolution shared by all overlay widgets.

Extracted from ``overlay._font`` so every widget (and the legacy clock) shares
one cache and one fallback chain. Monospaced faces are preferred first so
clock digits don't jitter as they change.
"""
from __future__ import annotations

import os
import hashlib
from io import BytesIO
from pathlib import Path

from PIL import ImageFont

from lumi.log import logger
from lumi.cache import ByteCache

_FONT_DIRS = [
    "/usr/share/fonts/TTF",
    "/usr/share/fonts/truetype/dejavu",
    "/usr/share/fonts/dejavu",
    "/usr/share/fonts/truetype/liberation",
    "/usr/share/fonts/liberation",
    "/usr/share/fonts",
    str(Path.home() / ".local/share/fonts"),
    str(Path.home() / ".fonts"),
]
# Monospaced figures first (stable digit widths), then solid fallbacks.
_FONT_FILES = [
    "FantasqueSansMNerdFontMono-Bold.ttf",
    "DejaVuSansMono-Bold.ttf",
    "DejaVuSans-Bold.ttf",
]


class FontResolver:
    """Resolves a TrueType font at a given pixel size, caching the result."""

    def __init__(self) -> None:
        self._cache = ByteCache(max_entries=128, max_bytes=16 * 1024 * 1024)
        self.cache_token = object()

    def get(self, size: int, asset=None):
        size = max(1, min(512, int(size)))
        if asset is not None:
            key = ("asset", asset["sha256"], size, asset.get("style", "file-default"))
            cached = self._cache.get(key)
            if cached is not None:
                return cached
            path = Path(asset["path"])
            if path.is_symlink() or path.stat().st_size != asset["bytes"] or asset["bytes"] > 2 * 1024 * 1024:
                raise ValueError("Bundled font changed or exceeds its size limit.")
            data = path.read_bytes()
            if hashlib.sha256(data).hexdigest() != asset["sha256"]:
                raise ValueError("Bundled font checksum changed.")
            font = ImageFont.truetype(BytesIO(data), size)
            if asset.get("style") == "Regular":
                try:
                    variations = font.get_variation_names()
                except OSError:
                    variations = []  # A static file already supplies its face.
                if variations:
                    if b"Regular" not in variations:
                        raise ValueError("Selected variable font has no Regular instance.")
                    font.set_variation_by_name(b"Regular")
            self._cache.put(key, font, 2 * len(data) + size * size * 4)
            return font
        key = ("default", size)
        cached = self._cache.get(key)
        if cached is not None:
            return cached
        for name in _FONT_FILES:
            for d in _FONT_DIRS:
                p = os.path.join(d, name)
                if os.path.isfile(p):
                    try:
                        if os.path.getsize(p) > 16 * 1024 * 1024:
                            continue
                        data = Path(p).read_bytes()
                        f = ImageFont.truetype(BytesIO(data), size)
                        self._cache.put(key, f, 2 * len(data) + size * size * 4)
                        return f
                    except Exception:  # pragma: no cover - corrupt font
                        pass
        # First miss logs once, then the builtin is cached silently.
        if not getattr(self, "_warned", False):
            logger.warning("overlay: no TrueType font found; using PIL builtin.")
            self._warned = True
        try:
            f = ImageFont.load_default(size=size)  # type: ignore[call-arg]
        except TypeError:
            f = ImageFont.load_default()
        self._cache.put(key, f, size * size * 4 + 4096)
        return f
