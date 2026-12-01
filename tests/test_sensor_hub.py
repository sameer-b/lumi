from datetime import datetime
from types import SimpleNamespace
from unittest.mock import Mock, patch
import json
import threading
import time

from lumi import overlay, sensors
from lumi.sensor_hub import SensorHub, wire_snapshot
from lumi.performance import Recorder


class CPU(sensors.PsutilSource):
    def __init__(self):
        self._psutil = object()
        self.calls = 0
        self.data = {"cpu.freq": (4200., "MHz", 0.), "cpu.temp": (50., "°C", .5)}
    def poll(self):
        self.calls += 1
        return self.data


class Temperature(sensors.LmSensorsSource):
    def __init__(self):
        self._bin = "fake"
        self.calls = 0
        self.data = {"cpu.temp": (55., "°C", .55)}
    def poll(self):
        self.calls += 1
        return self.data


def test_owner_views_share_providers_and_poll_at_independent_intervals():
    now = [0.]
    cpu, temperature = CPU(), Temperature()
    hub = SensorHub([cpu, temperature], clock=lambda: now[0], autostart=False)
    first, second = hub.view(["cpu.freq", "cpu.temp"]), hub.view(["cpu.temp"])
    first.poll()
    hub.poll_due()
    first.poll(); second.poll()
    assert cpu.calls == temperature.calls == 1
    assert first.get("cpu.temp").value == 55
    now[0] = 10.
    hub.poll_due()
    assert cpu.calls == 2 and temperature.calls == 1
    now[0] = 15.
    temperature.data = {}
    hub.poll_due()
    assert hub.snapshot(["cpu.temp"])["cpu.temp"].value == 50
    now[0] = 20.
    cpu.data = {}
    hub.poll_due()
    assert "cpu.temp" not in hub.snapshot(["cpu.temp"])


def test_preview_lease_temporarily_increases_sample_rate_and_expires():
    now = [0.]
    cpu, temperature = CPU(), Temperature()
    hub = SensorHub([cpu, temperature], clock=lambda: now[0], autostart=False)
    hub.snapshot(["cpu.freq", "cpu.temp"], preview=True)
    hub.poll_due()
    now[0] = 2.
    hub.poll_due()
    assert cpu.calls == 2 and temperature.calls == 1
    now[0] = 6.
    hub.poll_due()
    assert cpu.calls == 2 and temperature.calls == 1


def test_snapshot_is_independent_and_cached_reads_do_not_grow_history():
    hub = SensorHub([CPU()], autostart=False)
    hub.activate(["cpu.freq"])
    hub.poll_due()
    first = hub.snapshot(["cpu.freq"])
    first["cpu.freq"].value = -1
    first["cpu.freq"].history.append(-1)
    second = hub.snapshot(["cpu.freq"])
    assert second["cpu.freq"].value == 4200
    assert list(second["cpu.freq"].history) == [4200]


def test_slow_backend_does_not_block_snapshot_readers_and_stops_cleanly():
    entered, release = threading.Event(), threading.Event()
    cpu = CPU()
    def slow():
        entered.set()
        release.wait(3)
        return cpu.data
    cpu.poll = slow
    hub = SensorHub([cpu])
    try:
        hub.activate(["cpu.freq"])
        assert entered.wait(1)
        start = time.monotonic()
        assert hub.snapshot(["cpu.freq"]) == {}
        assert time.monotonic() - start < .2
        release.set()
    finally:
        release.set()
        hub.close()
    assert not hub._thread.is_alive()
    assert hub.snapshot(["cpu.freq"], preview=True) == {}
    assert not hub._thread.is_alive()


def test_clock_only_hub_starts_no_native_worker():
    cpu = CPU()
    hub = SensorHub([sensors.TimeSource(), cpu])
    view = hub.view(["clock.time"])
    view.poll()
    assert view.get("clock.time").text
    assert cpu.calls == 0
    assert hub._thread is None
    hub.close()


def test_expired_backend_data_is_not_kept_forever():
    now = [0.]
    hub = SensorHub([CPU()], clock=lambda: now[0], autostart=False)
    hub.activate(["cpu.freq"])
    hub.poll_due()
    now[0] = 100.
    assert hub.snapshot(["cpu.freq"]) == {}


def test_wire_snapshots_trim_history_to_protocol_budget():
    cpu = CPU()
    cpu.data = {f"cpu.freq.channel{index}": (4200.123456789, "MHz", .123456789) for index in range(64)}
    now = [0.]
    hub = SensorHub([cpu], clock=lambda: now[0], autostart=False)
    keys = list(cpu.data)
    hub.activate(keys)
    for _ in range(120):
        hub.poll_due()
        now[0] += 10
    result = wire_snapshot(hub, {"keys": keys})
    assert len(json.dumps(result)) < 60000
    assert len(result["samples"]) == 64
    assert all(len(value["history"]) <= 120 for value in result["samples"].values())


class WallClock:
    now_value = datetime(2026, 11, 30, 12, 34, 10)
    @classmethod
    def now(cls):
        return cls.now_value


class ClockSamples:
    def poll(self):
        pass
    def get(self, key):
        return sensors.Sample(key, text=WallClock.now_value.strftime("%b %d" if key == "clock.date" else "%H:%M"))


def test_clock_rendering_waits_for_visible_boundary_and_catches_wall_jumps():
    WallClock.now_value = datetime(2026, 11, 30, 12, 34, 10)
    with patch.object(overlay, "datetime", WallClock):
        renderer = overlay.OverlayRenderer({"layout": "clock"}, metrics=ClockSamples(), log_frames=False)
        assert renderer.tick(Mock())
        assert renderer.interval == 50
        assert not renderer.clock_changed
        WallClock.now_value = datetime(2026, 11, 30, 12, 35, 0)
        assert renderer.clock_changed
        assert renderer.tick(Mock())
        assert renderer.interval == 60
        WallClock.now_value = datetime(2026, 11, 30, 9, 0, 0)
        assert renderer.clock_changed


def test_clock_transfer_crossing_boundary_requests_a_prompt_followup():
    WallClock.now_value = datetime(2026, 11, 30, 12, 34, 59)
    def send(frame):
        WallClock.now_value = datetime(2026, 11, 30, 12, 35, 7)
    with patch.object(overlay, "datetime", WallClock):
        renderer = overlay.OverlayRenderer({"layout": "clock"}, metrics=ClockSamples(), log_frames=False)
        assert renderer.tick(SimpleNamespace(push_overlay_frame=send))
        assert renderer.clock_changed
        assert renderer.interval == 1.


def test_date_only_layout_schedules_midnight():
    from lumi import faces
    document = faces.get("builtin:minimal-clock")
    document["layout"]["widgets"] = [widget for widget in document["layout"]["widgets"] if widget.get("data") == "clock.date"]
    WallClock.now_value = datetime(2026, 11, 30, 23, 59, 50)
    with patch.object(overlay, "datetime", WallClock):
        renderer = overlay.OverlayRenderer({"layout": "face", "face": {"definition": document}},
                                           metrics=ClockSamples(), log_frames=False)
        assert renderer.tick(Mock())
        assert renderer.interval == 10
        WallClock.now_value = datetime(2026, 12, 1, 0, 0, 0)
        assert renderer.clock_changed


def test_clock_sample_crossing_boundary_before_render_is_not_stale_for_a_minute():
    WallClock.now_value = datetime(2026, 11, 30, 12, 34, 59)
    class CrossingSamples:
        def __init__(self):
            self.polls = 0
        def poll(self):
            self.text = WallClock.now_value.strftime("%H:%M")
            self.polls += 1
            if self.polls == 2:
                WallClock.now_value = datetime(2026, 11, 30, 12, 35, 0)
        def get(self, key):
            return sensors.Sample(key, text=self.text)
    with patch.object(overlay, "datetime", WallClock):
        renderer = overlay.OverlayRenderer({"layout": "clock"}, metrics=CrossingSamples(), log_frames=False)
        assert renderer.tick(Mock())
        assert renderer.clock_changed
        assert renderer.interval == 1.


def test_preview_uses_owner_snapshots_without_native_polling_or_autostart():
    from lumi import service
    overlay._preview_poll_lock.acquire()
    with patch.object(service, "ServiceClient") as client, \
            patch.object(service, "ensure_service") as start, \
            patch.object(sensors, "default_sources", side_effect=AssertionError("native poll")):
        client.return_value.request.return_value = {"samples": {"cpu.freq": {
            "value": 4200., "rate": 0., "unit": "MHz", "text": None, "history": [4200.]}}}
        overlay._poll_preview_metrics(["cpu.freq"])
    assert overlay._preview_metrics["cpu.freq"].value == 4200
    start.assert_not_called()
    assert not overlay._preview_poll_lock.locked()


def test_recorder_accepts_concurrent_sampler_and_owner_updates():
    recorder = Recorder()
    def update():
        for _ in range(1000):
            recorder.increment("shared")
            recorder.duration("shared", .001)
    workers = [threading.Thread(target=update) for _ in range(4)]
    for worker in workers:
        worker.start()
    for _ in range(20):
        recorder.snapshot()
    for worker in workers:
        worker.join()
    assert recorder.snapshot()["counters"]["shared"] == 4000
    assert recorder.snapshot()["stages"]["shared"]["count"] == 4000


def test_long_refresh_delay_reduces_polling_and_preview_demand_still_wins():
    now=[0.];cpu,temperature=CPU(),Temperature()
    hub=SensorHub([cpu,temperature],clock=lambda:now[0],autostart=False)
    view=hub.view(['cpu.freq','cpu.temp'],interval=60)
    view.poll();hub.poll_due()
    for value in range(1,60):now[0]=value;hub.poll_due()
    assert cpu.calls==temperature.calls==1
    now[0]=60;hub.poll_due()
    assert cpu.calls==temperature.calls==2
    now[0]=62;hub.snapshot(['cpu.freq'],preview=True);hub.poll_due()
    assert cpu.calls==3
    now[0]=64;hub.poll_due();assert cpu.calls==4
    hub.activate(['cpu.freq','cpu.temp'],interval=None)
    assert hub._period(cpu)==2  # Preview lease still active.
    now[0]=70;assert hub._period(cpu)==10
    assert hub._period(temperature)==15
