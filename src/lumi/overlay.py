"""Live overlays for the 2.1" round panel (e.g. a clock or system stats over media).

Architecture (mirrors the official ID-COOLING app's Theme/GraphItem/M_Data):

  SOURCES (sensors.Metrics)  →  WIDGETS (widgets.*)  →  LAYOUT (layouts.*)
       named metrics              reusable renderers      ordered composition
                                    │
                                    ▼
              this module: compose one RGBA layer, diff vs the previous frame,
              and push the changed region via the persistent-overlay protocol.

Persistence mechanism (confirmed on the 2.1" rev C, ROM 89): one cmd 202
(colours) + one cmd 208 (mask) establishes a layer that the device keeps over
the playing video, so we only re-push when the frame actually changes.

Config is JSON at ``~/.config/lumi/overlay.json``: ``{"enabled", "layout"}``.
The legacy ``"preset"`` key is read as an alias of ``"layout"`` and is still
written back for backward compatibility with older callers.
"""
from __future__ import annotations

import threading
import time
import json
import hashlib
from datetime import datetime, timedelta
from dataclasses import dataclass
from pathlib import Path
from typing import Optional

import numpy as np
from PIL import Image

from lumi import defaults, layouts
from lumi.cache import ByteCache
from lumi.log import logger
from lumi.performance import count, measure, timed
from lumi.sensors import Metrics, sources_for_keys
from lumi.storage import ConfigError, SCHEMA_VERSION, Store
from lumi.widgets import DrawContext
from lumi.widgets.fonts import FontResolver

# Overlay config lives next to the rest of lumi's persisted state.
STATE_DIR = Path.home() / ".config" / "lumi"
CONFIG_FILE = STATE_DIR / "overlay.json"

DEFAULT_CONFIG: dict = {"enabled": True, "layout": "clock"}

STAT_LABELS = {
    "cpu.freq": "CPU frequency",
    "cpu.temp": "CPU temperature",
    "gpu.temp": "GPU temperature",
}


def stat_settings(cfg: dict) -> dict:
    """Validate persisted readout settings, in the panel's 480px coordinates."""
    result = {}
    stored = cfg.get("stats", {})
    if not isinstance(stored, dict):
        stored = {}
    for i, key in enumerate(STAT_LABELS):
        raw = stored.get(key, {})
        if not isinstance(raw, dict):
            raw = {}

        def number(name, default, lo, hi, raw=raw):
            try:
                return max(lo, min(hi, int(raw.get(name, default))))
            except (TypeError, ValueError, OverflowError):
                return default

        def color(name, default, raw=raw):
            value = raw.get(name, default)
            if (isinstance(value, str) and len(value) == 7 and value.startswith("#")
                    and all(c in "0123456789abcdefABCDEF" for c in value[1:])):
                return value
            return default

        source = raw.get("source", key)
        result[key] = {**raw,
            "enabled": bool(raw.get("enabled", True)),
            "source": source if isinstance(source, str) and source else key,
            "x": number("x", 240, 0, 479),
            "y": number("y", 180 + i * 60, 0, 479),
            "size": number("size", 30, 8, 96),
            "color": color("color", "#FFFFFF"),
            "background_color": color("background_color", "#0C0E16"),
            "background_opacity": number("background_opacity", 100, 0, 100),
        }
        if key == "cpu.freq":
            result[key]["unit"] = "GHz" if raw.get("unit") == "GHz" else "MHz"
    return result


# --- layout helpers --------------------------------------------------------

def get_layout(cfg: Optional[dict]):
    """Resolve the active Layout from a config dict (``layout`` or legacy
    ``preset`` key)."""
    cfg = cfg or {}
    if cfg.get("layout") == "face":
        from lumi.faces import compile_layout
        saved = cfg.get("face", {})
        return compile_layout(saved.get("definition"), saved.get("options"))
    if (cfg.get("layout") or cfg.get("preset")) == "sensors":
        widgets = []
        for key, settings in stat_settings(cfg).items():
            if settings["enabled"]:
                label = {"cpu.freq": "CPU", "cpu.temp": "CPU", "gpu.temp": "GPU"}[key]
                widgets.append({
                    "type": "text", "data": settings["source"],
                    "format": label + (" {value:.1f}{unit}" if settings.get("unit") == "GHz"
                                       else " {value:.0f}{unit}"),
                    "unit": settings.get("unit"),
                    "placeholder": label + " --",
                    "pos": [settings["x"], settings["y"]],
                    "plate": {
                        "color": settings["background_color"],
                        "alpha": round(settings["background_opacity"] * 255 / 100),
                        "pad": 6, "radius": 5,
                    },
                    "size": settings["size"], "color": settings["color"],
                })
        return layouts.Layout.from_spec({"id": "sensors", "interval": 2.0, "widgets": widgets})
    return layouts.load_layout(cfg.get("layout") or cfg.get("preset"))


def layout_interval(cfg: Optional[dict]) -> float:
    return float(get_layout(cfg).interval)


# --- config ----------------------------------------------------------------

def _normalize_config(user):
    if not isinstance(user, dict):
        raise ConfigError("Overlay settings must be an object.")
    cfg = {**DEFAULT_CONFIG, **user, "schema_version": SCHEMA_VERSION}
    cfg["enabled"] = bool(cfg["enabled"])
    if cfg.get("transfer_mode", "auto") not in ("auto", "conservative"):
        raise ConfigError("Transfer mode must be auto or conservative.")
    layout = user.get("layout") or user.get("preset") or "clock"
    cfg["layout"] = layout if isinstance(layout, str) and layout else "clock"
    # Keep temporarily unavailable custom layouts and extension fields intact.
    stored = user.get("stats", {})
    cfg["stats"] = dict(stored) if isinstance(stored, dict) else {}
    cfg["stats"].update(stat_settings(user))
    cfg["preset"] = cfg["layout"]
    if "face" in cfg:
        from lumi.faces import validate, normalize_options
        saved = cfg["face"]
        if not isinstance(saved, dict) or not isinstance(saved.get("id"), str):
            raise ConfigError("Invalid saved face selection.")
        definition = validate(saved.get("definition"))
        cfg["face"] = {"id": saved["id"], "definition": definition,
                       "options": normalize_options(definition, saved.get("options"))}
    elif cfg["layout"] == "face":
        raise ConfigError("Face layout needs a saved definition.")
    return cfg


def _config_store():
    # Keep the historical recovery fallback for an existing corrupt config.
    # The personalized profile is only the default of an absent config file.
    fresh = not CONFIG_FILE.exists() and not CONFIG_FILE.is_symlink()
    return Store(CONFIG_FILE, _normalize_config,
                 lambda: _normalize_config(defaults.initial_overlay() if fresh else DEFAULT_CONFIG))


def load_config() -> dict:
    """Read validated settings without replacing corrupt or newer-schema data."""
    return _config_store().read(create=True)


def save_config(cfg: dict) -> None:
    _config_store().write(cfg)


def save_face_selection(selection: dict, face_id: str) -> None:
    """Commit/restore only face fields, preserving edits made during USB I/O."""
    def update(cfg):
        cfg.update(enabled=selection["enabled"], layout=selection["layout"])
        if "face" in selection:
            cfg["face"] = selection["face"]
        else:
            cfg.pop("face", None)
        options = cfg.get("face_options", {})
        options = dict(options) if isinstance(options, dict) else {}
        selected = selection.get("face_options", {})
        if isinstance(selected, dict) and face_id in selected:
            options[face_id] = selected[face_id]
        else:
            options.pop(face_id, None)
        cfg["face_options"] = options
        return cfg
    _config_store().update(update)


def set_transfer_mode(mode):
    if mode not in ("auto", "conservative"):
        raise ValueError("Transfer mode must be auto or conservative.")
    _config_store().update(lambda cfg: {**cfg, "transfer_mode": mode})


def forget_face_options(face_id: str) -> None:
    """Use edited Face defaults next time, retaining the active panel snapshot."""
    def update(cfg):
        options = cfg.get("face_options", {})
        if isinstance(options, dict):
            cfg["face_options"] = {key: value for key, value in options.items() if key != face_id}
        return cfg
    _config_store().update(update)


def set_stat_settings(stats: dict) -> None:
    """Change readouts without overwriting another client's enable/layout change."""
    def update(cfg):
        for key, settings in stats.items():
            stored = cfg["stats"].get(key, {})
            cfg["stats"][key] = {**stored, **settings} if isinstance(stored, dict) and isinstance(settings, dict) else settings
        return cfg
    _config_store().update(update)


def set_enabled(enabled: bool) -> None:
    _config_store().update(lambda cfg: {**cfg, "enabled": bool(enabled)})


def set_layout(layout_id: str) -> None:
    """Select the active overlay layout (persisted; picked up on next enable)."""
    if layout_id == "face":
        if not load_config().get("face"):
            raise ConfigError("Choose a face from the Faces gallery first.")
    elif layout_id != "sensors" and layout_id not in layouts.all_specs():
        logger.warning(f"overlay: unknown layout {layout_id!r}; ignoring.")
        return
    _config_store().update(lambda cfg: {**cfg, "layout": layout_id})


def set_preset(preset_id: str) -> None:
    """Back-compat alias for :func:`set_layout`."""
    set_layout(preset_id)


def list_layouts() -> list:
    """Layouts for the GUI dropdown / ``--list``: ``[{"id", "label"}, ...]``."""
    return layouts.list_layouts() + [{"id": "sensors", "label": "Configurable sensors"}]


def list_presets() -> list:
    """Back-compat alias for :func:`list_layouts`."""
    return list_layouts()


# --- rendering -------------------------------------------------------------

_preview_metrics = {}
_preview_fonts = FontResolver()
_preview_poll_lock = threading.Lock()
_preview_last_poll = 0.0
_preview_layouts = ByteCache(max_entries=4, max_bytes=4 * (512 * 1024 + 65536))


def _poll_preview_metrics(keys):
    global _preview_metrics, _preview_last_poll
    try:
        from lumi.service import ServiceClient
        from lumi.sensor_hub import decode_samples
        snapshot = {}
        keys = list(dict.fromkeys(keys))
        for offset in range(0, len(keys), 16):
            response = ServiceClient(timeout=2).request("metrics", keys=keys[offset:offset + 16])
            snapshot.update(decode_samples(response["samples"]))
        _preview_metrics = snapshot
    except Exception as e:
        _preview_metrics = {}
        logger.debug(f"overlay: preview snapshot unavailable: {e}")
    finally:
        _preview_last_poll = time.monotonic()
        _preview_poll_lock.release()


def render_layer(cfg: dict, panel: int, now: datetime) -> Image.Image:
    """Render the active layout to a transparent RGBA layer. Shared by the
    device push path and the GUI preview (WYSIWYG). Reads owner snapshots in the
    background so external sensor tools never block Qt or duplicate normal polling."""
    layout = get_layout(cfg)
    try:
        spec = json.dumps([[widget.type, widget.data, widget.cfg] for widget in layout.widgets], sort_keys=True, allow_nan=False)
        if len(spec.encode()) <= 65536:
            key = hashlib.sha256(spec.encode()).digest()
            cached = _preview_layouts.get(key)
            if cached is None:
                _preview_layouts.put(key, layout, 512 * 1024 + len(spec.encode()))
            else:
                layout = cached
    except (TypeError, ValueError):
        pass
    if time.monotonic() - _preview_last_poll >= 1 and _preview_poll_lock.acquire(False):
        threading.Thread(target=_poll_preview_metrics, args=(layout.keys,), name="lumi-preview-sensors",
                         daemon=True).start()
    ctx = DrawContext(panel=panel, now=now, metrics=_preview_metrics, fonts=_preview_fonts)
    return layout.render(ctx)


# --- wire format -----------------------------------------------------------

def encode_mask(bgra: bytes, w: int, h: int, cap: int = 65000) -> bytes:
    """Visibility mask of the overlay, ported from the official app's
    ``smethod_33`` (SPACE_LCD ``洔.柶``).

    Emits one 5-byte record per run of *visible*
    pixels (alpha > 15): ``[start_index BE24][run_length BE16]``. No colour
    bytes — it just tells the device which regions to composite over the video.
    Sent as the cmd 208 (0xD0) payload alongside cmd 202 (the colours).

    Runs cross scan lines. For compatibility, a capped run skips one pixel
    before restarting, as in the reference loop. Dimensions fit 24-bit pixel
    indices and cap fits the 16-bit run-length field.
    """
    if type(w) is not int or type(h) is not int or w < 0 or h < 0 or w * h > 0x1000000:
        raise ValueError("Mask dimensions must fit the 24-bit pixel address space.")
    if type(cap) is not int or not 1 <= cap <= 65535:
        raise ValueError("Mask run cap must be an integer between 1 and 65535.")
    n = w * h
    if not n:
        return b""
    visible = np.frombuffer(bgra, dtype=np.uint8, count=n * 4)[3::4] > 15
    # Detect boundaries in flat pixel order: a run can cross scan lines.
    changes = np.empty(n + 1, dtype=np.bool_)
    changes[0], changes[n] = visible[0], visible[-1]
    np.not_equal(visible[1:], visible[:-1], out=changes[1:n])
    boundaries = np.flatnonzero(changes)
    starts = boundaries[::2]
    lengths = boundaries[1::2] - starts
    if not len(starts):
        return b""
    if lengths.max() > cap:
        # Preserve the reference loop's cap behavior: the pixel immediately
        # after a full run is skipped before a new run begins.
        parts = (lengths + cap) // (cap + 1)
        groups = np.repeat(np.arange(len(starts)), parts)
        offsets = np.arange(len(groups)) - np.repeat(np.cumsum(parts) - parts, parts)
        positions = starts[groups] + offsets * (cap + 1)
        lengths = np.minimum(cap, starts[groups] + lengths[groups] - positions)
        starts = positions
    out = np.empty((len(starts), 5), dtype=np.uint8)
    out[:, 0] = (starts >> 16) & 0xFF
    out[:, 1] = (starts >> 8) & 0xFF
    out[:, 2] = starts & 0xFF
    out[:, 3] = (lengths >> 8) & 0xFF
    out[:, 4] = lengths & 0xFF
    result = out.tobytes()
    # The device's cmd 208 mask parser has a finite buffer. Empirically, a
    # layout near/above ~400 records / ~2000 bytes starts dropping regions (the
    # 'sysstats' layout with a full 360° arc ring blew past this and only the
    # temperature rendered). Warn so over-budget layouts are easy to spot.
    nrec = len(starts)
    if nrec > 400:
        logger.warning(
            f"overlay mask is large ({nrec} records, {len(result)} bytes); "
            f"the device may drop some regions. Avoid full-circle arcs/rings "
            f"(each scan line through a ring is a record) and prefer text/bars.")
    return result


# --- renderer --------------------------------------------------------------

@dataclass(frozen=True)
class EncodedOverlay:
    """Immutable color/mask pair prepared from one frame for a single send."""
    width: int
    height: int
    bgra: bytes
    mask: bytes

    def __post_init__(self):
        if type(self.width) is not int or type(self.height) is not int or self.width < 1 or self.height < 1:
            raise ValueError("Encoded overlay dimensions must be positive integers.")
        if not isinstance(self.bgra, bytes) or len(self.bgra) != self.width * self.height * 4:
            raise ValueError("Encoded overlay colors must match its dimensions.")
        if not isinstance(self.mask, bytes) or not self.mask or len(self.mask) % 5:
            raise ValueError("Encoded overlay needs complete, nonempty mask records.")


def encode_frame(image, width, height):
    """Encode the same color/mask payloads for physical sends and benchmarks."""
    from lumi.lcd.serialize import image_to_BGRA
    if image.size != (width, height):
        raise ValueError("Overlay image dimensions must match the panel.")
    with measure("overlay.bgra"):
        bgra, _ = image_to_BGRA(image)
    with measure("overlay.mask"):
        mask = encode_mask(bgra, width, height)
    # Keep a corner pixel behind the round bezel for the empty-mask firmware path.
    return EncodedOverlay(width, height, bgra, mask or b"\x00\x00\x00\x00\x01")

class OverlayRenderer:
    """Renders one overlay frame and pushes the changed region to the device.

    Maintains the previous RGBA layer to skip re-pushing identical frames. Call
    ``tick(dev)`` once per refresh interval. ``reset()`` drops history (e.g.
    after the base media changes) so the next tick re-pushes the full overlay.
    """

    def __init__(self, cfg: dict, panel: int = 480, *, metrics=None, log_frames=True, prepared_layout=None):
        self.panel = panel
        self._log_frames = log_frames
        self.layout = prepared_layout if prepared_layout is not None else get_layout(cfg)
        self._clock_keys = frozenset(self.layout.keys)
        self._clock_only = bool(self._clock_keys) and self._clock_keys <= {"clock.time", "clock.date"}
        self._checked_at = self._sent_at = None
        self._checked_clock = self._sent_clock = None
        self.metrics = metrics if metrics is not None else Metrics(sources_for_keys(self.layout.keys))
        self._face_budget = cfg.get("layout") == "face"
        self._budget_warned = False
        self._render_error = None
        self.fonts = FontResolver()
        self._prev: Optional[np.ndarray] = None  # previous layer (H,W,4) uint8
        self._ticks = 0
        try:
            with measure("sensors.poll"):
                self.metrics.poll()  # prime so the first frame has real data
        except Exception as e:
            logger.warning(f"overlay: initial metric poll failed: {e}")

    @property
    def interval(self) -> float:
        if self._clock_only and self._prev is not None and self._sent_at is not None:
            now = datetime.now()
            if self._clock_bucket(now) == self._sent_clock:
                boundary = now.replace(second=0, microsecond=0) + timedelta(minutes=1) if "clock.time" in self._clock_keys else (
                    now.replace(hour=0, minute=0, second=0, microsecond=0) + timedelta(days=1))
                return max(.1, (boundary - now).total_seconds())
        return float(self.layout.interval)

    def _clock_bucket(self, now):
        return (now.strftime("%H:%M") if "clock.time" in self._clock_keys else None,
                now.strftime("%b %d") if "clock.date" in self._clock_keys else None)

    @property
    def clock_changed(self):
        return (self._clock_only and self._prev is not None and self._checked_at is not None
                and self._clock_bucket(datetime.now()) != self._checked_clock)

    def reset(self) -> None:
        self._prev = None

    @timed("overlay.tick")
    def tick(self, dev) -> bool:
        """Render one frame and push it if changed. Returns True if pushed."""
        self._ticks += 1
        count("overlay.ticks")
        try:
            with measure("sensors.poll"):
                self.metrics.poll()
        except Exception as e:
            logger.warning(f"overlay: metric poll failed: {e}")
        now = datetime.now()
        self._checked_at = now
        if self._clock_only:
            rendered = list(self._clock_bucket(now))
            for index, key in enumerate(("clock.time", "clock.date")):
                sample = self.metrics.get(key) if key in self._clock_keys else None
                if sample is not None and sample.text is not None:
                    rendered[index] = sample.text
            self._checked_clock = tuple(rendered)
        ctx = DrawContext(panel=self.panel, now=now,
                          metrics=self.metrics, fonts=self.fonts)
        try:
            with measure("overlay.render"):
                new = np.asarray(self.layout.render(ctx))
            self._render_error = None
        except Exception as exc:
            count("overlay.render_failures")
            message = str(exc)
            if message != self._render_error:
                logger.warning("Overlay rendering failed; keeping the previous frame: %s", message)
                self._render_error = message
            return False
        with measure("overlay.diff"):
            changed = self._prev is None or bool(np.any(new != self._prev))
        due = (self._ticks % 60 == 0)
        if not (changed or due):
            count("overlay.unchanged_skips")
            return False
        try:
            frame = encode_frame(Image.fromarray(new, mode="RGBA"), self.panel, self.panel)
            if self._face_budget and changed:
                from lumi.faces import MASK_BUDGET
                with measure("overlay.budget"):
                    over_budget = len(frame.mask) // 5 > MASK_BUDGET
                if over_budget:
                    count("overlay.budget_skips")
                    if not self._budget_warned:
                        logger.warning("Face frame exceeds the panel mask budget; keeping the previous frame.")
                        self._budget_warned = True
                    return False
                self._budget_warned = False
            # Safety re-establishment every 60 ticks, in case the overlay layer
            # was cleared externally (media change, glitch).
            self._prev = new
            dev.push_overlay_frame(frame)
            self._sent_at = now
            self._sent_clock = self._checked_clock
            count("overlay.frames_sent")
            if self._log_frames:
                logger.info("overlay frame sent (cmd 202 + 208; visual display is not acknowledged)")
            return True
        except OSError:
            # The serial link is gone (USB drop, port closed, ...). Propagate so
            # the caller can stop the loop and reconnect, instead of retrying
            # every tick — spamming a dead device churns the serial port and can
            # wedge the panel. (serial.SerialException is an OSError subclass.)
            self._prev = None
            count("overlay.send_failures")
            raise
        except Exception as e:
            count("overlay.send_failures")
            logger.warning(f"overlay: push failed: {e}")
            self._prev = None  # force a full re-push next tick
            return False


# --- loop (thread wrapper for the daemon / CLI) ----------------------------

class OverlayLoop:
    """Drives an ``OverlayRenderer`` on a background thread.

    The caller owns the ``Device`` (and thus the serial port); the loop only
    reads ``dev.lcd`` via ``dev.push_overlay_frame``. Stop the loop before using
    the device for other serial work or closing it.
    """

    def __init__(self, dev, cfg: Optional[dict] = None, panel: int = 480):
        self.dev = dev
        cfg = cfg if cfg is not None else load_config()
        self.renderer = OverlayRenderer(cfg, panel)
        self.interval = float(self.renderer.interval)
        self._stop = threading.Event()
        self._thread: Optional[threading.Thread] = None
        self.error: Optional[OSError] = None

    def start(self) -> None:
        if self._thread and self._thread.is_alive():
            return
        self._stop.clear()
        self.error = None
        self._thread = threading.Thread(target=self._run, name="lumi-overlay", daemon=True)
        self._thread.start()
        logger.info("overlay loop started")

    def stop(self, timeout: Optional[float] = None) -> None:
        self._stop.set()
        t = self._thread
        if t and t.is_alive():
            t.join(timeout=timeout)
            if t.is_alive():
                raise TimeoutError("Overlay transfer is still running; serial port must remain open.")
        self._thread = None
        logger.info("overlay loop stopped")

    def _run(self) -> None:
        while not self._stop.is_set():
            try:
                self.renderer.tick(self.dev)
            except OSError as e:
                self.error = e
                self._stop.set()
                logger.error(f"overlay connection lost; stopping refresh: {e}")
                break
            except Exception as e:  # never let the loop die silently
                logger.warning(f"overlay tick error: {e}")
            # Wait the interval, but wake promptly on stop.
            self._stop.wait(self.interval)
