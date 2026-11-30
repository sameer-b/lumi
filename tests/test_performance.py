import json
from types import SimpleNamespace
from unittest.mock import Mock, patch

import pytest
from PIL import Image

from lumi import cli, faces, media, overlay, sensors
from lumi.device import Device
from lumi.performance import MAX_COUNTERS, MAX_STAGES, Recorder, benchmark, count, measure, recording


def test_aggregates_remain_bounded_and_snapshots_are_independent():
    recorder = Recorder()
    for index in range(1000):
        recorder.duration(f"stage{index}", .002)
        recorder.increment(f"counter{index}")
    assert len(recorder.stages) == MAX_STAGES
    assert len(recorder.counters) == MAX_COUNTERS
    recorder.duration("stage0", .004, failed=True)
    report = recorder.snapshot()
    assert report["stages"]["stage0"]["mean_ms"] == 3
    assert report["stages"]["stage0"]["failures"] == 1
    report["stages"]["stage0"]["count"] = 0
    report["counters"]["counter0"] = -1
    assert recorder.snapshot()["stages"]["stage0"]["count"] == 2
    assert recorder.snapshot()["counters"]["counter0"] == 1
    assert len(json.dumps(recorder.snapshot())) < 65536


def test_scopes_record_failure_without_swallowing_it_and_restore_context():
    outer, inner = Recorder(), Recorder()
    with recording(outer):
        count("before")
        with pytest.raises(OSError):
            with recording(inner), measure("failure"):
                count("inside")
                raise OSError("USB disconnected")
        count("after")
    count("outside")
    assert outer.counters == {"before": 1, "after": 1}
    assert inner.counters == {"inside": 1}
    assert inner.stages["failure"]["failures"] == 1


def test_memory_fields_are_unavailable_when_proc_cannot_be_read():
    recorder = Recorder()
    with patch("lumi.performance.Path.read_text", side_effect=OSError("proc unavailable")):
        result = recorder.snapshot()
    assert result["process"]["rss_bytes"] is None
    assert result["process"]["peak_rss_bytes"] is None
    assert result["process"]["cpu_s"] >= 0


def test_sensor_subprocess_attempts_and_provider_errors_are_counted():
    lm, nvidia = sensors.LmSensorsSource(), sensors.NvidiaSource()
    lm._bin, nvidia._bin = "sensors", "nvidia-smi"
    broken = sensors.Source()
    broken.poll = Mock(side_effect=RuntimeError("sensor unavailable"))
    recorder = Recorder()
    with recording(recorder), patch.object(sensors.subprocess, "run", return_value=SimpleNamespace(returncode=0, stdout="")) as run:
        sensors.Metrics([lm, nvidia, broken]).poll()
    assert run.call_count == recorder.counters["sensors.subprocess_attempts"] == 2
    assert recorder.stages["sensors.other"]["failures"] == 1
    assert recorder.stages["sensors.lm_sensors"]["count"] == 1
    assert recorder.stages["sensors.nvidia"]["count"] == 1


def _device():
    device = Device.__new__(Device)
    device.width = device.height = 480
    device.lcd = SimpleNamespace(WriteData=Mock(), serial_flush_input=Mock(), serial_flush_output=Mock())
    return device


def test_transfer_measurements_keep_wire_bytes_and_waits_unchanged():
    device, recorder = _device(), Recorder()
    with recording(recorder), patch.object(media, "read_text", return_value="") as read:
        device.push_overlay_frame(Image.new("RGBA", (480, 480)))
    assert [call.args[1] for call in read.call_args_list] == [2., 2., .3, 3.]
    assert all(call.kwargs == {"flush_input": False} for call in read.call_args_list)
    assert recorder.counters["usb.overlay.wait_budget_ms"] == 7300
    assert recorder.counters["overlay.color_bytes"] == 480 * 480 * 4
    assert recorder.counters["overlay.mask_bytes"] == 5
    writes = [call.args[0] for call in device.lcd.WriteData.call_args_list]
    assert writes[0][0] == 0xCA
    assert writes[-2][0] == 0xD0
    assert writes[-1].startswith(b"\x00\x00\x00\x00\x01\xef\x69")
    assert len(writes) == recorder.counters["usb.helper_write_calls"]
    assert sum(map(len, writes)) == recorder.counters["usb.wire_bytes"]
    assert recorder.stages["overlay.transfer"]["failures"] == 0


def test_partial_transfer_records_failure_and_successful_write_bytes_only():
    device, recorder = _device(), Recorder()
    device.lcd.WriteData.side_effect = [None, OSError("USB stalled")]
    with recording(recorder), patch.object(media, "read_text", return_value=""):
        with pytest.raises(OSError, match="stalled"):
            device.push_overlay_frame(Image.new("RGBA", (480, 480)))
    assert recorder.counters["usb.helper_write_calls"] == 1
    assert recorder.counters["usb.wire_bytes"] == 250
    assert "overlay.color_bytes" not in recorder.counters
    assert recorder.stages["usb.overlay.color_write"]["failures"] == 1
    assert recorder.stages["overlay.transfer"]["failures"] == 1


def test_reply_measurements_separate_polling_from_drain_sleeps():
    recorder = Recorder()
    now = [0.]
    replies = [b"ack"]
    lcd = SimpleNamespace(serial_readall=lambda: replies.pop() if replies else b"", serial_flush_input=Mock())
    with recording(recorder), patch.object(media.time, "monotonic", side_effect=lambda: now[0]), \
            patch.object(media.time, "sleep", side_effect=lambda seconds: now.__setitem__(0, now[0] + seconds)):
        assert media.read_text(lcd, .1, flush_input=False) == "ack"
    assert recorder.counters["usb.reply_bytes"] == 3
    assert recorder.stages["usb.read_sleep"]["count"] == recorder.counters["usb.read_polls"] - 1
    assert recorder.stages["usb.read_text"]["count"] == 1
    lcd.serial_flush_input.assert_not_called()


@pytest.mark.parametrize("changing,sent,skipped", [(True, 5, 0), (False, 1, 4)])
def test_benchmark_exercises_renderer_and_encoder_without_tools_or_hardware(tmp_path, monkeypatch, changing, sent, skipped):
    monkeypatch.setattr(faces, "USER_DIR", tmp_path / "faces")
    with patch("serial.Serial", side_effect=AssertionError("serial opened")), \
            patch.object(sensors, "default_sources", side_effect=AssertionError("native sensors polled")), \
            patch("subprocess.run", side_effect=AssertionError("tool launched")):
        result = benchmark(frames=5, changing=changing)
    assert result["benchmark"]["hardware_io"] is False
    assert result["counters"]["overlay.frames_sent"] == sent
    assert result["counters"].get("overlay.unchanged_skips", 0) == skipped
    assert result["stages"]["overlay.bgra"]["count"] == sent
    assert "usb.overlay.wait_budget_ms" not in result["counters"]
    assert "sensors.subprocess_attempts" not in result["counters"]


def test_static_benchmark_keeps_periodic_overlay_reestablishment():
    result = benchmark(frames=61, changing=False)
    assert result["counters"]["overlay.frames_sent"] == 2
    assert result["counters"]["overlay.unchanged_skips"] == 59


def test_perf_cli_never_autostarts_and_benchmark_json_is_clean(capsys):
    with patch("lumi.service.ensure_service") as start, patch("lumi.service.ServiceClient") as client:
        client.return_value.request.side_effect = FileNotFoundError("No socket")
        assert cli.main(["perf", "--json"]) == 2
        start.assert_not_called()
    assert cli.main(["benchmark", "--frames", "2", "--json"]) == 0
    assert json.loads(capsys.readouterr().out)["counters"]["overlay.frames_sent"] == 2
    assert cli.main(["benchmark", "--frames", "1001"]) == 2


def test_noisy_reply_drains_have_absolute_time_and_byte_bounds():
    now = [0.]
    def noisy():
        now[0] += .1
        return b'noise'
    lcd = SimpleNamespace(serial_readall=noisy)
    with patch.object(media.time, "monotonic", side_effect=lambda: now[0]):
        with pytest.raises(OSError, match='did not settle'):
            media.read_text(lcd, .1, flush_input=False)
    assert now[0] <= 1.3
    lcd.serial_readall = lambda: b'x' * (64 * 1024 + 1)
    with pytest.raises(OSError, match='64 KiB'):
        media.read_text(lcd, .1, flush_input=False)


@pytest.mark.parametrize('timeout', [float('inf'), float('nan'), -1, 31, True])
def test_invalid_reply_windows_are_rejected_before_flushing(timeout):
    lcd = Mock()
    with pytest.raises(ValueError):
        media.read_text(lcd, timeout)
    lcd.serial_flush_input.assert_not_called()
