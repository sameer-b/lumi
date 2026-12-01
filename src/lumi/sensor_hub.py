"""One background native-sensor sampler shared by owner renderers and previews."""
from collections import deque
from itertools import islice
import math
import json
import threading
import time

from lumi import sensors
from lumi.log import logger
from lumi.performance import measure, recording

PREVIEW_LEASE = 5.
MAX_CHANNELS = 1024


class SensorHub:
    def __init__(self, sources=None, recorder=None, clock=time.monotonic, autostart=True):
        self.sources = sensors.default_sources() if sources is None else sources
        self.recorder, self.clock, self.autostart = recorder, clock, autostart
        self._registry = sensors.Metrics([])
        self._active = ()
        self._active_interval = None
        self._active_provider_ids = set()
        self._preview = {}
        self._data, self._sampled, self._due = {}, {}, {}
        self._lock = threading.RLock()
        self._poll_lock = threading.Lock()
        self._wake, self._stop = threading.Event(), threading.Event()
        self._thread = None
        self._closed = False

    def _period(self, source):
        external = isinstance(source, (sensors.LmSensorsSource, sensors.NvidiaSource))
        period = 15. if external else 10.
        if self._active_interval is not None and id(source) in self._active_provider_ids:
            period = max(period, self._active_interval)
        if self._preview.get(id(source), 0.) > self.clock():
            return min(period, 5. if external else 2.)
        return period

    @staticmethod
    def _available(source):
        if isinstance(source, (sensors.LmSensorsSource, sensors.NvidiaSource)):
            return bool(source._bin)
        if isinstance(source, sensors.PsutilSource):
            return source._psutil is not None
        return True

    def _needed(self, now):
        selected = sensors.sources_for_keys(self._active, self.sources) if self._active else []
        self._preview = {key: expiry for key, expiry in self._preview.items() if expiry > now}
        return [source for source in self.sources if not isinstance(source, sensors.TimeSource)
                and self._available(source) and (source in selected or id(source) in self._preview)]

    def _start(self):
        if not self.autostart:
            return
        with self._lock:
            if self._closed:
                return
            if self._thread is not None and self._thread.is_alive():
                return
            if not self._needed(self.clock()):
                return
            self._stop.clear()
            self._thread = threading.Thread(target=self._run, name="lumi-sensor-hub", daemon=True)
            self._thread.start()

    def activate(self, keys, interval=None):
        if interval is not None and (type(interval) not in (int, float) or not math.isfinite(interval) or not 2 <= interval <= 60):
            raise ValueError('Sensor update delay must be between 2 and 60 seconds.')
        keys = tuple(dict.fromkeys(keys))
        with self._lock:
            self._closed = False
            if keys != self._active or interval != self._active_interval:
                previous = self._needed(self.clock())
                changed_interval = interval != self._active_interval
                self._active = keys
                self._active_interval = interval
                self._active_provider_ids = {id(source) for source in sensors.sources_for_keys(keys, self.sources)}
                for source in self._needed(self.clock()):
                    if source not in previous:
                        self._due[id(source)] = 0.
                    elif changed_interval:
                        self._due[id(source)] = self._sampled.get(id(source), float('-inf')) + self._period(source)
                self._wake.set()
        self._start()

    def view(self, keys, interval=None):
        return HubView(self, keys, interval)

    @staticmethod
    def _clean(data):
        cleaned = {}
        for key, sample in islice(data.items(), MAX_CHANNELS):
            try:
                value, unit, rate = sample
                if (not isinstance(key, str) or len(key) > 256 or not isinstance(unit, str)
                        or len(unit) > 128 or not math.isfinite(value) or not math.isfinite(rate)):
                    continue
                cleaned[key] = (float(value), unit, float(rate))
            except (TypeError, ValueError):
                continue
        return cleaned

    def _merge(self, now, fresh=()):
        merged = {}
        for source in self.sources:
            key = id(source)
            if now - self._sampled.get(key, float("-inf")) <= max(10., 2 * self._period(source)):
                merged.update(self._data.get(key, {}))
        self._registry.update(merged, set(fresh))

    def poll_due(self):
        """Single-pump entry point, also used by deterministic scheduler tests."""
        if self._stop.is_set() or not self._poll_lock.acquire(False):
            return
        try:
            with self._lock:
                selected = self._needed(self.clock())
            for source in selected:
                key = id(source)
                with self._lock:
                    if self.clock() < self._due.get(key, 0.):
                        continue
                provider = "psutil" if isinstance(source, sensors.PsutilSource) else (
                    "lm_sensors" if isinstance(source, sensors.LmSensorsSource) else (
                    "nvidia" if isinstance(source, sensors.NvidiaSource) else "other"))
                try:
                    with recording(self.recorder), measure("sensors." + provider):
                        data = self._clean(source.poll())
                except Exception as exc:
                    logger.warning("Sensor hub %s failed: %s", provider, type(exc).__name__)
                    data = {}
                with self._lock:
                    if self._stop.is_set():
                        return
                    now = self.clock()
                    self._data[key], self._sampled[key] = data, now
                    self._due[key] = now + self._period(source)
                    self._merge(now, data)
        finally:
            self._poll_lock.release()

    def snapshot(self, keys, preview=False):
        keys = tuple(dict.fromkeys(keys))
        with self._lock:
            now = self.clock()
            if preview and keys:
                for source in sensors.sources_for_keys(keys, self.sources):
                    if not isinstance(source, sensors.TimeSource):
                        if self._preview.get(id(source), 0.) <= now:
                            period = 5. if isinstance(source, (sensors.LmSensorsSource, sensors.NvidiaSource)) else 2.
                            self._due[id(source)] = min(self._due.get(id(source), 0.), self._sampled.get(id(source), float("-inf")) + period)
                        self._preview[id(source)] = now + PREVIEW_LEASE
                self._wake.set()
            fresh = ()
            if any(key.startswith("clock.") for key in keys):
                for source in self.sources:
                    if isinstance(source, sensors.TimeSource):
                        try:
                            with recording(self.recorder), measure("sensors.clock"):
                                data = self._clean(source.poll())
                        except Exception:
                            data = {}
                        self._data[id(source)], self._sampled[id(source)] = data, now
                        fresh = data
                        break
            self._merge(now, fresh)
            snapshot = self._registry.snapshot(keys)
            # Match merge precedence when several providers expose the same key.
            for source in self.sources:
                period = self._period(source)
                age = max(0., now - self._sampled.get(id(source), float('-inf')))
                if age <= max(10., 2 * period):
                    for key in self._data.get(id(source), {}):
                        if key in snapshot:
                            snapshot[key].age_s = age
                            snapshot[key].stale = age > period
        self._start()
        return snapshot

    def _run(self):
        while not self._stop.is_set():
            self._wake.clear()
            self.poll_due()
            with self._lock:
                now = self.clock()
                selected = self._needed(now)
                deadlines = [self._due.get(id(source), now) for source in selected]
                deadlines.extend(self._preview.values())
                delay = max(.05, min(deadlines) - now) if deadlines else None
            self._wake.wait(delay)

    def close(self):
        with self._lock:
            self._closed = True
        self._stop.set()
        self._wake.set()
        thread = self._thread
        if thread is not None:
            thread.join(timeout=4)
        with self._lock:
            self._active = ()
            self._active_interval = None
            self._active_provider_ids.clear()
            self._preview.clear()
            self._data.clear()
            self._registry.update({})


class HubView:
    def __init__(self, hub, keys, interval=None):
        self.hub, self.keys = hub, tuple(keys)
        self.interval = interval
        self._snapshot = {}

    def poll(self):
        self.hub.activate(self.keys, self.interval)
        self._snapshot = self.hub.snapshot(self.keys)

    def get(self, key):
        return self._snapshot.get(key)


def decode_samples(data):
    result = {}
    for key, fields in data.items():
        try:
            value, rate = float(fields["value"]), float(fields["rate"])
            if not math.isfinite(value) or not math.isfinite(rate):
                continue
            age = fields.get('age_s')
            if type(age) not in (int, float) or not math.isfinite(age) or age < 0:
                age = None
            result[key] = sensors.Sample(key, value=value, rate=rate, unit=fields["unit"], text=fields.get("text"),
                history=deque((float(value) for value in fields.get("history", [])[-sensors.HISTORY:] if math.isfinite(float(value))), maxlen=sensors.HISTORY),
                age_s=age, stale=fields.get('stale') is True)
        except (KeyError, TypeError, ValueError):
            continue
    return result


def wire_snapshot(hub, params):
    keys = params.get("keys", [])
    if (set(params) - {"keys"} or not isinstance(keys, list) or len(keys) > 64
            or any(not isinstance(key, str) or not 0 < len(key) <= 256 or not key.isprintable() for key in keys)):
        raise ValueError("Metrics requests need at most 64 printable channel IDs.")
    if hub is None:
        return {"available": False, "samples": {}}
    samples = hub.snapshot(keys, preview=True)
    history = sensors.HISTORY
    while True:
        result = {"available": True, "samples": {key: {"value": sample.value, "unit": sample.unit,
            "rate": sample.rate, "text": sample.text, "age_s": sample.age_s, "stale": sample.stale, "history": list(sample.history)[-history:] if history else []}
            for key, sample in samples.items()}}
        if len(json.dumps(result, allow_nan=False).encode()) < 60000:
            return result
        if not history:
            raise ValueError("Metrics response is too large; request fewer channels.")
        history //= 2
