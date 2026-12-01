"""Overlay layouts — lumi's analogue of the official app's ``Theme``
(``UsbMonitorL/Theme.cs``): an ordered list of widgets with geometry and data
bindings, declared as a spec dict.

A layout is panel-agnostic in principle, but geometry is authored in 480-space
(Lumi targets the 2.1" round panel). Built-ins live here as Python modules
(so they can reference the palette); user overlays are JSON files dropped into
``~/.config/lumi/overlays/*.json`` — the safe, text-based replacement for the
official ``.turtheme`` binary format.
"""
from __future__ import annotations

import json
import hashlib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Dict, List, Optional

from PIL import Image

from lumi.log import logger
from lumi.cache import ByteCache
from lumi.performance import count
from lumi.widgets import DrawContext, make_widget
from lumi.widgets.primitives import TextWidget, PlateWidget

STATE_DIR = Path.home() / ".config" / "lumi"
USER_DIR = STATE_DIR / "overlays"


@dataclass
class Layout:
    """A composable overlay: an ordered list of widgets rendered alpha-over."""
    id: str
    label: str = ""
    interval: float = 1.0
    widgets: list = field(default_factory=list)
    strict: bool = False
    _static: ByteCache = field(default_factory=lambda: ByteCache(max_entries=64, max_bytes=512 * 1024), repr=False, compare=False)

    @classmethod
    def from_spec(cls, spec: dict) -> "Layout":
        widgets = []
        for w in spec.get("widgets", []):
            try:
                widgets.append(make_widget(w))
            except Exception as e:
                if spec.get("strict"):
                    raise
                logger.warning(f"layout {spec.get('id')}: bad widget {w!r}: {e}")
        return cls(
            id=str(spec.get("id", "layout")),
            label=str(spec.get("label", spec.get("id", "layout"))),
            interval=float(spec.get("interval", 1.0)),
            widgets=widgets,
            strict=bool(spec.get("strict", False)),
        )

    @property
    def keys(self) -> List[str]:
        ks: List[str] = []
        for w in self.widgets:
            ks.extend(getattr(w, "keys", []) or [])
        return ks

    def render(self, ctx: DrawContext, *, cache_static=True) -> Image.Image:
        canvas = Image.new("RGBA", (ctx.panel, ctx.panel), (0, 0, 0, 0))
        for index, w in enumerate(self.widgets):
            cache_key = None
            render_text = None
            dynamic_text = type(w) is TextWidget and bool(w.keys)
            cache_kind = "text" if dynamic_text else "static"
            if (cache_static and type(w) in (TextWidget, PlateWidget)
                    and (not w.keys or dynamic_text) and hasattr(ctx.fonts, "cache_token")):
                try:
                    spec = hashlib.sha256(json.dumps(w.cfg, sort_keys=True, allow_nan=False).encode()).digest()
                    cache_key = (index, w.type, ctx.panel, spec, ctx.fonts.cache_token)
                    if dynamic_text:
                        value = w._text_string(ctx)[0]
                        if not isinstance(value, str):
                            raise TypeError("Uncacheable text value")
                        # Capture once: a sampler can change between keying and drawing.
                        render_text = value
                        cache_key += (hashlib.sha256(value.encode()).digest(),)
                    cached = self._static.get(cache_key)
                    if cached is not None:
                        position, tile = cached
                        if tile is not None:
                            canvas.alpha_composite(tile, dest=position)
                        count(f"layout.{cache_kind}_cache_hits")
                        continue
                    count(f"layout.{cache_kind}_cache_misses")
                except Exception:
                    # Optional acceleration must preserve normal render/error handling.
                    cache_key = None
            try:
                layer = w.render(ctx, text=render_text) if render_text is not None else w.render(ctx)
            except Exception as e:
                if self.strict:
                    raise
                logger.warning(f"widget {getattr(w, 'type', w)} render failed: {e}")
                continue
            if layer is not None:
                if cache_key is not None:
                    bounds = layer.getbbox()
                    size = (bounds[2] - bounds[0]) * (bounds[3] - bounds[1]) * 4 + 256 if bounds else 256
                    if size <= self._static.max_bytes:
                        tile = layer.crop(bounds) if bounds else None
                        position = bounds[:2] if bounds else (0, 0)
                        self._static.put(cache_key, (position, tile), size)
                canvas = Image.alpha_composite(canvas, layer)
        return canvas


# --- built-in registry -----------------------------------------------------

def _load_builtins() -> Dict[str, dict]:
    """Import the built-in layout modules and collect their SPEC dicts."""
    from lumi.layouts import clock, sysstats, analog  # noqa: F401 (side-effect)
    out: Dict[str, dict] = {}
    for mod in (clock, sysstats, analog):
        spec = getattr(mod, "SPEC", None)
        if isinstance(spec, dict) and spec.get("id"):
            out[spec["id"]] = spec
    return out


def _user_specs() -> Dict[str, dict]:
    """Load user overlay JSON files from USER_DIR (best-effort)."""
    out: Dict[str, dict] = {}
    if not USER_DIR.is_dir():
        return out
    for p in sorted(USER_DIR.glob("*.json")):
        try:
            spec = json.loads(p.read_text())
            if isinstance(spec, dict) and spec.get("id"):
                out[str(spec["id"])] = spec
        except Exception as e:
            logger.warning(f"overlay: skipping user layout {p.name}: {e}")
    return out


def all_specs() -> Dict[str, dict]:
    """All layouts: built-ins overlaid by user files (user wins on id clash)."""
    specs = _load_builtins()
    specs.update(_user_specs())
    return specs


def list_layouts() -> list:
    """For the GUI dropdown / ``--list``: ``[{"id", "label"}, ...]``."""
    return [{"id": i, "label": s.get("label", i)} for i, s in all_specs().items()]


def get_spec(layout_id: Optional[str]) -> Optional[dict]:
    if not layout_id:
        return None
    return all_specs().get(layout_id)


def load_layout(layout_id: Optional[str]) -> Layout:
    """Resolve ``layout_id`` to a Layout, falling back to 'clock'."""
    spec = get_spec(layout_id)
    if spec is None:
        if layout_id:
            logger.warning(f"overlay: unknown layout {layout_id!r}; using 'clock'.")
        spec = get_spec("clock") or {"id": "clock", "label": "Clock", "widgets": []}
    return Layout.from_spec(spec)
