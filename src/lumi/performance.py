"""Bounded, thread-safe owner/sampler measurements; no polling or log sink."""
from contextlib import contextmanager
from contextvars import ContextVar
from functools import wraps
import math
import os
from pathlib import Path
import resource
import time
import threading

_ACTIVE = ContextVar("lumi_performance", default=None)
MAX_STAGES = 64
MAX_COUNTERS = 32


class Recorder:
    def __init__(self):
        self._lock = threading.Lock()
        self.started = time.perf_counter()
        self.cpu_started = time.process_time()
        usage = resource.getrusage(resource.RUSAGE_SELF)
        self.switches = (usage.ru_nvcsw, usage.ru_nivcsw)
        self.stages = {}
        self.counters = {}

    def duration(self, name, seconds, failed=False):
        with self._lock:
            self._duration(name, seconds, failed)

    def _duration(self, name, seconds, failed=False):
        if not math.isfinite(seconds) or seconds < 0:
            return
        if name not in self.stages:
            if len(self.stages) >= MAX_STAGES:
                return
            self.stages[name] = {"count": 0, "failures": 0, "total_ms": 0., "min_ms": seconds * 1000,
                                 "max_ms": 0., "last_ms": 0.}
        item = self.stages[name]
        milliseconds = seconds * 1000
        item["count"] += 1
        item["failures"] += int(failed)
        item["total_ms"] += milliseconds
        item["min_ms"] = min(item["min_ms"], milliseconds)
        item["max_ms"] = max(item["max_ms"], milliseconds)
        item["last_ms"] = milliseconds

    def increment(self, name, amount=1):
        with self._lock:
            if name not in self.counters and len(self.counters) >= MAX_COUNTERS:
                return
            self.counters[name] = self.counters.get(name, 0) + amount

    def snapshot(self):
        elapsed = max(0., time.perf_counter() - self.started)
        cpu = max(0., time.process_time() - self.cpu_started)
        usage = resource.getrusage(resource.RUSAGE_SELF)
        try:
            memory = {line.split(":", 1)[0]: int(line.split()[1]) * 1024
                      for line in Path("/proc/self/status").read_text().splitlines()
                      if line.startswith(("VmRSS:", "VmHWM:"))}
        except (OSError, ValueError, IndexError):
            memory = {}
        with self._lock:
            stages = {name: {**item, "mean_ms": item["total_ms"] / item["count"]}
                      for name, item in sorted(self.stages.items())}
            counters = dict(sorted(self.counters.items()))
        return {"schema_version": 1, "elapsed_s": elapsed,
                "process": {"pid": os.getpid(), "cpu_s": cpu,
                            "cpu_percent": 100 * cpu / elapsed if elapsed else 0.,
                            "rss_bytes": memory.get("VmRSS"), "peak_rss_bytes": memory.get("VmHWM"),
                            "voluntary_context_switches": usage.ru_nvcsw - self.switches[0],
                            "involuntary_context_switches": usage.ru_nivcsw - self.switches[1]},
                "stages": stages, "counters": counters}


@contextmanager
def recording(recorder):
    token = _ACTIVE.set(recorder)
    try:
        yield
    finally:
        _ACTIVE.reset(token)


def count(name, amount=1):
    recorder = _ACTIVE.get()
    if recorder is not None:
        recorder.increment(name, amount)


@contextmanager
def measure(name):
    recorder = _ACTIVE.get()
    if recorder is None:
        yield
        return
    start = time.perf_counter()
    failed = False
    try:
        yield
    except BaseException:
        failed = True
        raise
    finally:
        recorder.duration(name, time.perf_counter() - start, failed)


def timed(name):
    def decorate(function):
        @wraps(function)
        def wrapped(*args, **kwargs):
            with measure(name):
                return function(*args, **kwargs)
        return wrapped
    return decorate


def benchmark(face_id="builtin:telemetry", frames=120, changing=True):
    """Run the production renderer/encoder with sample sensors and no device I/O."""
    if type(frames) is not int or not 1 <= frames <= 1000:
        raise ValueError("Benchmark frames must be between 1 and 1000.")
    import platform
    import PIL
    import numpy
    from lumi import __version__, faces, overlay

    definition = faces.get(face_id)
    faces.check_budget(definition)

    class Samples:
        def __init__(self):
            self.iteration = 0
            self.values = {}

        def poll(self):
            self.values = faces.sample_metrics(changing and bool(self.iteration % 2))
            self.iteration += 1

        def get(self, key):
            return self.values.get(key)

    class Sink:
        def push_overlay_frame(self, frame):
            count("overlay.color_bytes", len(frame.bgra))
            count("overlay.mask_bytes", len(frame.mask))
            count("overlay.mask_runs", len(frame.mask) // 5)

    recorder = Recorder()
    with recording(recorder):
        renderer = overlay.OverlayRenderer({"layout": "face", "face": {"definition": definition, "options": {}}},
                                           metrics=Samples(), log_frames=False)
        sink = Sink()
        for _ in range(frames):
            renderer.tick(sink)
    result = recorder.snapshot()
    host = os.uname()
    result["benchmark"] = {"sensor_data": "synthetic", "hardware_io": False, "face_id": face_id,
                           "frames": frames, "changing": changing, "panel": [480, 480],
                           "lumi_version": __version__, "python": platform.python_version(),
                           "platform": " ".join((host.sysname, host.release, host.machine)), "logical_cpus": os.cpu_count(),
                           "pillow": PIL.__version__, "numpy": numpy.__version__}
    return result


def report(result, json_output=False):
    import json
    if json_output:
        print(json.dumps(result, indent=2, allow_nan=False))
        return
    sample = result.get("benchmark")
    print("Synthetic Face benchmark (no hardware I/O)" if sample else "Lumi owner performance (since service start)")
    if sample:
        print(f"Face: {sample['face_id']}; {sample['frames']} ticks; "
              + ("changing" if sample["changing"] else "static") + " sample readings")
    process = result["process"]
    print(f"Elapsed: {result['elapsed_s']:.3f}s; CPU: {process['cpu_s']:.3f}s "
          f"({process['cpu_percent']:.2f}% of one core on average)")
    rss = process["rss_bytes"]
    print(f"RSS: {rss / 1048576:.2f} MiB" if rss is not None else "RSS: unavailable")
    peak = process["peak_rss_bytes"]
    print(f"Peak RSS (process image): {peak / 1048576:.2f} MiB" if peak is not None else "Peak RSS: unavailable")
    print(f"{'Stage':<39} {'Calls':>7} {'Mean ms':>10} {'Max ms':>10} {'Failures':>9}")
    for name, stage in result["stages"].items():
        print(f"{name:<39} {stage['count']:>7} {stage['mean_ms']:>10.3f} {stage['max_ms']:>10.3f} {stage['failures']:>9}")
    for name, value in result["counters"].items():
        print(f"{name}: {value}")
