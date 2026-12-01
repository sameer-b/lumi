import json
import socket
import threading
import time
from types import SimpleNamespace
from unittest.mock import Mock, patch

import pytest

from lumi import DeviceError, cli, overlay, service, session, state


@pytest.fixture
def panel_session(tmp_path, monkeypatch):
    for name in ("STATE_FILE", "BRIGHTNESS_FILE", "UPLOADS_FILE"):
        monkeypatch.setattr(state, name, tmp_path / name)
    monkeypatch.setattr(state, "STATE_DIR", tmp_path)
    monkeypatch.setattr(overlay, "STATE_DIR", tmp_path)
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    overlay.save_config({"enabled": False})
    dev = Mock(width=480, height=480)
    dev.lcd.sub_revision = "C"
    dev.lcd.rom_version = 89
    dev.lcd.display_id = "test"
    owner = session.PanelSession()
    owner.dev = dev
    owner.connection_state = "ready"
    return owner


def test_attach_never_replays_or_reopens_an_existing_session(panel_session):
    with patch.object(session, "Device") as device, patch.object(session.media, "play_stored") as play:
        assert panel_session.connect()["state"] == "ready"
        panel_session.connect()
    device.assert_not_called()
    play.assert_not_called()
    panel_session.dev.close.assert_not_called()


def test_initial_connect_restores_media_only_once(panel_session):
    dev = panel_session.dev
    panel_session.dev = None
    state.save_last("video", "/tmp/clip.mp4", device_name="/mnt/SDCARD/video/clip.mp4")
    with patch.object(session, "Device", return_value=dev) as device, \
            patch.object(session.media, "play_stored", return_value=True) as play:
        panel_session.connect()
        panel_session.connect()
    device.assert_called_once()
    play.assert_called_once_with(dev.lcd, "/mnt/SDCARD/video/clip.mp4", stop_first=False)


def test_overlay_replacement_does_not_restart_media_or_clear_first(panel_session):
    dev = panel_session.dev
    renderer = Mock(interval=2)
    with patch.object(overlay, "OverlayRenderer", return_value=renderer), \
            patch.object(session.media, "play_stored") as play:
        panel_session.configure_overlay(True)
    renderer.tick.assert_called_once_with(dev)
    play.assert_not_called()
    dev.clear_overlay.assert_not_called()
    assert panel_session.next_frame > time.monotonic()
    panel_session.configure_overlay(False)
    dev.clear_overlay.assert_called_once()
    assert panel_session.renderer is None


def test_tick_waits_until_after_completed_transfer(panel_session):
    renderer = Mock(interval=2)
    panel_session.renderer = renderer
    panel_session.next_frame = 0
    with patch.object(session.time, "monotonic", side_effect=[10, 18]):
        panel_session.tick()
    assert panel_session.next_frame == 20


def test_lost_link_closes_once_and_respects_reconnect_backoff(panel_session):
    dev = panel_session.dev
    panel_session.renderer = Mock()
    panel_session.renderer.tick.side_effect = OSError("USB stalled")
    panel_session.next_frame = 0
    with pytest.raises(OSError, match="USB stalled"):
        panel_session.tick()
    dev.close.assert_called_once()
    assert panel_session.connection_state == "recovering"
    with patch.object(session, "Device") as reopen:
        panel_session.tick()
    reopen.assert_not_called()


def test_deliberate_power_off_is_not_undone_by_status_or_ticks(panel_session):
    dev = panel_session.dev
    panel_session.power_off()
    dev.screen_off.assert_called_once()
    dev.close.assert_called_once()
    with patch.object(session, "Device") as reopen:
        panel_session.connect()
        panel_session.tick()
    reopen.assert_not_called()
    assert panel_session.status()["state"] == "powered_off"


def test_offline_overlay_settings_apply_on_future_connection(panel_session):
    panel_session.dev = None
    with patch.object(session, "Device") as device:
        panel_session.configure_overlay(False)
        assert overlay.load_config()["enabled"] is False
        panel_session.configure_overlay(True)
        assert overlay.load_config()["enabled"] is True
    device.assert_not_called()


def test_image_playback_is_persisted_for_restart(panel_session):
    with patch.object(session.media, "play_image_stored", return_value=True):
        panel_session.play("face.jpg", mode="image")
    assert state.load_last()["kind"] == "image"
    assert state.load_last()["device_name"] == "/mnt/SDCARD/img/face.jpg"


class FakeSession:
    """Records actual execution threads to catch accidental handler-thread I/O."""
    def __init__(self):
        self.emit = lambda *args: None
        self.execution_threads = []
        self.count = 0
        self.close = Mock()
        self.lost = Mock()
        self.started = threading.Event()
        self.release = threading.Event()
        self.completed = threading.Event()

    def tick(self):
        self.execution_threads.append(threading.get_ident())

    def status(self):
        return {"count": self.count, "state": "ready", "info": "Simulated panel",
                "width": 480, "height": 480, "brightness": 50, "playing": None}

    def connect(self):
        return self.status()

    def library(self, mode="video"):
        return {"files": [], "capacity": []}

    def apply_face(self, face_id, options=None):
        self.execution_threads.append(threading.get_ident())
        return {"face_id": face_id, "options": options}

    def brightness(self, level):
        self.execution_threads.append(threading.get_ident())
        self.emit("progress", "Setting brightness", .5)
        self.count += 1
        return {"level": level}

    def upload(self, path=None, source_path=None):
        self.execution_threads.append(threading.get_ident())
        if path is not None:
            from pathlib import Path
            self.upload_input = (Path(path).read_bytes(), source_path, path)
            self.completed.set()
            return {"uploaded": True}
        self.started.set()
        self.release.wait(3)
        self.count += 1
        self.completed.set()
        return {"uploaded": True}


@pytest.fixture
def running_service(tmp_path):
    fake = FakeSession()
    server = service.ControlServer(fake, path=tmp_path / "run" / "control.sock")
    stop = threading.Event()
    errors = []

    def run():
        try:
            server.run(stop, power_off=False)
        except Exception as exc:
            errors.append(exc)

    worker = threading.Thread(target=run)
    worker.start()
    assert server.ready.wait(3), errors
    try:
        yield server, fake, worker
    finally:
        fake.release.set()
        stop.set()
        worker.join(4)
        assert not worker.is_alive()
        assert not errors


def test_concurrent_clients_share_one_serial_execution_thread(running_service):
    server, fake, owner = running_service
    results = []
    clients = [threading.Thread(target=lambda level=level: results.append(
        service.ServiceClient(server.path).request("brightness", level=level))) for level in range(8)]
    for client in clients:
        client.start()
    for client in clients:
        client.join(3)
    assert len(results) == fake.count == 8
    assert set(fake.execution_threads) == {owner.ident}
    assert server.path.stat().st_mode & 0o777 == 0o600


def test_face_options_roundtrip_on_the_owner_thread(running_service):
    server, fake, owner = running_service
    result = service.ServiceClient(server.path).request(
        "apply_face", face_id="builtin:telemetry", options={"frequency_unit": "GHz"})
    timing = result.pop('apply_timing')
    assert timing['queue_ms'] >= 0 and timing['operation_ms'] >= 0
    assert result == {"face_id": "builtin:telemetry", "options": {"frequency_unit": "GHz"}}
    assert set(fake.execution_threads) == {owner.ident}


def test_performance_roundtrip_is_read_only_and_records_owner_operations(running_service):
    from lumi.performance import Recorder
    server, fake, owner = running_service
    fake.telemetry = Recorder()
    fake.performance = lambda: fake.telemetry.snapshot()
    client = service.ServiceClient(server.path)
    client.request("brightness", level=42)
    result = client.request("performance")
    assert result["stages"]["operation.brightness"]["count"] == 1
    assert result["stages"]["service.queue"]["count"] == 1
    assert "operation.performance" not in result["stages"]
    assert fake.count == 1
    assert set(fake.execution_threads) == {owner.ident}
    fake.close.assert_not_called()


def test_progress_and_result_roundtrip(running_service):
    server, fake, _ = running_service
    events = []
    result = service.ServiceClient(server.path).request("brightness", level=42,
                                                       callback=lambda *args: events.append(args))
    assert result == {"level": 42}
    assert events == [("progress", "Setting brightness", .5)]
    fake.close.assert_not_called()


def test_sensor_snapshot_endpoint_bypasses_an_active_transfer(running_service):
    server, fake, _ = running_service
    sender = threading.Thread(target=lambda: service.ServiceClient(server.path).request("upload"))
    sender.start()
    try:
        assert fake.started.wait(2)
        start = time.monotonic()
        result = service.ServiceClient(server.path, timeout=.5).request("metrics", keys=["cpu.freq"])
        assert time.monotonic() - start < .5
        assert result == {"available": False, "samples": {}}
        assert not fake.completed.is_set()
    finally:
        fake.release.set()
        sender.join(3)


def test_client_disconnect_does_not_cancel_accepted_upload(running_service):
    server, fake, _ = running_service
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.connect(str(server.path))
        client.sendall(service._encode({"operation": "upload", "params": {}}))
        assert fake.started.wait(2)
    fake.release.set()
    assert fake.completed.wait(2)
    assert service.ServiceClient(server.path).request("status")["count"] == 1
    fake.close.assert_not_called()


def test_queued_upload_survives_client_disconnect_and_source_replacement(running_service, tmp_path):
    from pathlib import Path
    server, fake, _ = running_service
    first = threading.Thread(target=lambda: service.ServiceClient(server.path).request("upload"))
    first.start()
    assert fake.started.wait(2)
    source = tmp_path / "prepared.mp4"
    source.write_bytes(b"original prepared bytes")
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.connect(str(server.path))
        client.sendall(service._encode({"operation": "upload", "params": {"path": str(source)}}))
        deadline = time.monotonic() + 2
        while server.requests.qsize() != 1 and time.monotonic() < deadline:
            time.sleep(.01)
        assert server.requests.qsize() == 1
        source.unlink()
        source.write_bytes(b"replacement content")
    fake.release.set()
    first.join(3)
    deadline = time.monotonic() + 3
    while not hasattr(fake, "upload_input") and time.monotonic() < deadline:
        time.sleep(.01)
    service.ServiceClient(server.path).request("status")
    data, original, pinned = fake.upload_input
    assert data == b"original prepared bytes"
    assert original == str(source)
    assert not Path(pinned).exists()
    assert source.read_bytes() == b"replacement content"


def test_rejected_upload_queue_closes_its_input_descriptor(running_service, tmp_path):
    import os
    import queue
    server, _, _ = running_service
    source = tmp_path / "clip.mp4"
    source.write_bytes(b"clip")
    descriptors = []
    open_file = os.open
    def tracked_open(*args, **kwargs):
        descriptor = open_file(*args, **kwargs)
        descriptors.append(descriptor)
        return descriptor
    with patch.object(service.os, "open", side_effect=tracked_open), \
            patch.object(server.requests, "put_nowait", side_effect=queue.Full):
        with pytest.raises(DeviceError, match="queue is full"):
            service.ServiceClient(server.path).request("upload", path=str(source))
    assert len(descriptors) == 1
    with pytest.raises(OSError):
        os.fstat(descriptors[0])


def test_shutdown_closes_inputs_for_queued_requests(running_service, tmp_path):
    import os
    server, fake, worker = running_service
    def first_request():
        try:
            service.ServiceClient(server.path).request("upload")
        except DeviceError:
            pass  # Explicit shutdown can close clients after the operation finishes.
    first = threading.Thread(target=first_request)
    first.start()
    assert fake.started.wait(2)
    source = tmp_path / "clip.mp4"
    source.write_bytes(b"clip")
    pending = service.Request("upload", {"path": str(source)})
    pending.pin_upload()
    descriptor = pending.input_fd
    server.requests.put_nowait(pending)
    server.request_stop.set()
    fake.release.set()
    first.join(3)
    worker.join(3)
    assert pending.input_fd is None
    with pytest.raises(OSError):
        os.fstat(descriptor)


@pytest.mark.parametrize("kind", ["empty", "directory", "fifo"])
def test_nonregular_or_empty_uploads_are_rejected_before_queueing(tmp_path, kind):
    import os
    path = tmp_path / "source"
    if kind == "empty":
        path.touch()
    elif kind == "directory":
        path.mkdir()
    else:
        os.mkfifo(path)
    request = service.Request("upload", {"path": str(path)})
    with pytest.raises(ValueError, match="regular file"):
        request.pin_upload()
    assert request.input_fd is None


def test_pinned_upload_persists_the_original_source_path(panel_session, tmp_path):
    path = tmp_path / "prepared.mp4"
    path.write_bytes(b"clip")
    panel_session.dev.upload_video.return_value = "/mnt/SDCARD/video/clip.mp4"
    panel_session.upload(str(path), source_path="/original/video.mp4")
    assert state.load_last()["path"] == "/original/video.mp4"


def test_oversized_upload_is_rejected_without_reading_its_contents(tmp_path):
    path = tmp_path / "oversized.mp4"
    with path.open("wb") as stream:
        stream.truncate(service.MAX_UPLOAD_BYTES + 1)
    request = service.Request("upload", {"path": str(path)})
    with pytest.raises(ValueError, match="512 MiB"):
        request.pin_upload()
    assert request.input_fd is None


def test_health_check_is_available_during_long_transfer(running_service):
    server, fake, _ = running_service
    upload = threading.Thread(target=lambda: service.ServiceClient(server.path).request("upload"))
    upload.start()
    try:
        assert fake.started.wait(2)
        assert service.ServiceClient(server.path, timeout=.5).request("ping")["lumi_version"]
    finally:
        fake.release.set()
        upload.join(3)


def test_second_service_does_not_unlink_or_close_first(running_service):
    server, fake, _ = running_service
    with pytest.raises(DeviceError, match="already owns"):
        service.ControlServer(FakeSession(), server.path).run()
    assert service.ServiceClient(server.path).request("ping")
    fake.close.assert_not_called()


def test_explicit_service_stop_closes_only_after_active_upload(running_service):
    server, fake, owner = running_service
    # Disconnect the uploader so this also exercises shutdown without a caller.
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.connect(str(server.path))
        client.sendall(service._encode({"operation": "upload", "params": {}}))
        assert fake.started.wait(2)
    assert service.ServiceClient(server.path).request("shutdown") == {"stopping": True}
    fake.close.assert_not_called()
    fake.release.set()
    owner.join(3)
    assert not owner.is_alive()
    assert fake.completed.is_set()
    fake.close.assert_called_once_with(power_off=False)
    assert not server.path.exists()


@pytest.mark.parametrize("message", [
    {"version": 999, "operation": "status"},
    {"version": 1, "operation": "close"},
    {"version": 1, "operation": "status", "params": []},
    ["not", "an", "object"],
])
def test_invalid_requests_are_rejected_without_device_work(running_service, message):
    server, fake, _ = running_service
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as client:
        client.settimeout(2)
        client.connect(str(server.path))
        client.sendall((json.dumps(message) + "\n").encode())
        result = json.loads(client.makefile("rb").readline())
    assert result["ok"] is False
    assert fake.count == 0


def test_progress_backlog_is_bounded_and_preserves_result():
    request = service.Request("upload", {})
    for _ in range(1000):
        request.publish({"event": "progress", "args": ["Uploading", .5]})
    request.publish({"ok": True, "result": "done"})
    assert request.events.qsize() == 128
    while request.events.qsize() > 1:
        request.events.get_nowait()
    assert request.events.get_nowait()["result"] == "done"


def test_cli_commands_use_service_without_opening_hardware():
    with patch.object(service, "ensure_service"), \
            patch.object(service, "ServiceClient") as client, \
            patch.object(session, "Device") as device:
        client.return_value.request.return_value = {}
        assert cli.main(["brightness", "55"]) == 0
    client.return_value.request.assert_called_once_with("brightness", level=55)
    device.assert_not_called()


def test_client_timeout_does_not_retry_mutating_operation(monkeypatch, tmp_path):
    connection = Mock()
    connection.__enter__ = Mock(return_value=connection)
    connection.__exit__ = Mock(return_value=False)
    connection.makefile.side_effect = socket.timeout()
    with patch.object(service.socket, "socket", return_value=connection):
        with pytest.raises(DeviceError, match="may still be running"):
            service.ServiceClient(tmp_path / "unused").request("play", name="clip.mp4")
    connection.sendall.assert_called_once()


def test_service_autostart_is_read_only_when_already_running():
    with patch.object(service, "ServiceClient") as client, \
            patch.object(service.subprocess, "run") as systemd, \
            patch.object(service.subprocess, "Popen") as spawn:
        client.return_value.request.return_value = {"lumi_version": "test"}
        service.ensure_service()
    client.return_value.request.assert_called_once_with("ping")
    systemd.assert_not_called()
    spawn.assert_not_called()


def test_service_status_does_not_autostart_when_stopped():
    with patch.object(service, "ServiceClient") as client, \
            patch.object(service, "ensure_service") as start:
        client.return_value.request.side_effect = FileNotFoundError()
        assert cli.main(["service", "status"]) == 1
    start.assert_not_called()


def test_real_gui_client_attaches_without_changing_service_session(running_service, qt_app, tmp_path, monkeypatch):
    from lumi.gui import MainWindow

    server, fake, _ = running_service
    monkeypatch.setattr(service, "control_path", lambda: server.path)
    monkeypatch.setattr(overlay, "STATE_DIR", tmp_path)
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    overlay.save_config({"enabled": False, "layout": "clock"})
    monkeypatch.setattr(MainWindow, "_refresh_ov_preview", lambda self: None)
    window = MainWindow()
    try:
        deadline = time.monotonic() + 3
        while window.status_label.text() != "Simulated panel" and time.monotonic() < deadline:
            qt_app.processEvents()
            time.sleep(.01)
        assert window.status_label.text() == "Simulated panel"
    finally:
        window.close()
        qt_app.processEvents()
    assert not window._ov_preview_timer.isActive()
    assert fake.count == 0
    fake.close.assert_not_called()
    assert service.ServiceClient(server.path).request("status")["state"] == "ready"


def test_video_is_prepared_in_client_before_serial_upload(tmp_path):
    from contextlib import nullcontext
    original = tmp_path / "source.gif"
    converted = tmp_path / "ready.mp4"
    with patch.object(cli, "_request") as request, \
            patch.object(session.media, "prepared_video", return_value=nullcontext(converted)) as transcode:
        request.side_effect = [{"width": 480, "height": 480}, {"destination": "/video/ready.mp4"}]
        assert cli.main(["gif", str(original)]) == 0
    transcode.assert_called_once_with(original, (480, 480), 0)
    assert request.call_args_list[0].args[1] == "connect"
    assert request.call_args_list[1].kwargs["path"] == str(converted)


def test_session_upload_never_runs_transcoder(panel_session, tmp_path):
    ready = tmp_path / "ready.mp4"
    ready.write_bytes(b"prepared")
    panel_session.dev.upload_video.return_value = "/mnt/SDCARD/video/ready.mp4"
    dev = panel_session.dev
    result = panel_session.upload(str(ready), play=False)
    assert result["destination"] == "/mnt/SDCARD/video/ready.mp4"
    assert dev.upload_video.call_args.kwargs["transcode"] is False
    assert panel_session.playing is None


def test_oversized_control_messages_are_rejected_before_socket_open():
    with patch.object(service.socket, "socket") as connection:
        with pytest.raises(DeviceError, match="too large"):
            service.ServiceClient().request("upload", path="x" * service.MAX_MESSAGE)
    connection.assert_not_called()


def test_explicit_stop_command_waits_for_owner_cleanup():
    path = Mock()
    path.exists.side_effect = [True, False]
    with patch.object(service, "ServiceClient") as client, \
            patch.object(service, "control_path", return_value=path), \
            patch("time.sleep") as sleep:
        client.return_value.request.return_value = {"stopping": True}
        assert cli.main(["service", "stop"]) == 0
    client.return_value.request.assert_called_once_with("shutdown")
    sleep.assert_called_once_with(.1)


def test_bad_local_media_does_not_drop_healthy_panel_connection(panel_session, tmp_path):
    invalid = tmp_path / "invalid.png"
    invalid.write_bytes(b"not an image")
    dev = panel_session.dev
    server = service.ControlServer(panel_session)
    request = service.Request("upload", {"path": str(invalid), "mode": "image"})
    with patch.object(session.media, "upload_image", side_effect=OSError("invalid image")):
        server._execute(request)
    responses = []
    while not request.events.empty():
        responses.append(request.events.get_nowait())
    assert responses[-1]["ok"] is False
    assert panel_session.dev is dev
    dev.close.assert_not_called()


def test_serial_command_failure_drops_connection_and_schedules_recovery(panel_session):
    import serial
    dev = panel_session.dev
    dev.set_brightness.side_effect = serial.SerialTimeoutException("USB stalled")
    request = service.Request("brightness", {"level": 40})
    service.ControlServer(panel_session)._execute(request)
    assert request.events.get_nowait()["ok"] is False
    dev.close.assert_called_once()
    assert panel_session.connection_state == "recovering"
    assert panel_session.next_connect > time.monotonic()


def test_performance_snapshot_does_not_wait_for_active_usb_operation(running_service):
    from lumi.performance import Recorder
    server, fake, owner = running_service
    fake.telemetry = Recorder()
    fake.performance = lambda: fake.telemetry.snapshot()
    result, errors = [], []
    def upload():
        try:
            result.append(service.ServiceClient(server.path).request("upload"))
        except Exception as exc:
            errors.append(exc)
    worker = threading.Thread(target=upload)
    worker.start()
    try:
        assert fake.started.wait(1)
        snapshot = service.ServiceClient(server.path, timeout=.5).request("performance")
        assert snapshot["schema_version"] == 1
        assert not fake.completed.is_set()
        assert server.requests.empty()
        assert set(fake.execution_threads) == {owner.ident}
        with pytest.raises(DeviceError, match="do not accept parameters"):
            service.ServiceClient(server.path, timeout=.5).request("performance", extra=True)
    finally:
        fake.release.set()
        worker.join(3)
    assert result == [{"uploaded": True}] and not errors


def test_protocol_failure_reconnects_without_treating_it_as_a_file_error():
    import errno
    owner=Mock()
    owner.apply_face.side_effect=OSError(errno.EPROTO,'Bad panel reply')
    server=service.ControlServer(session=owner)
    request=service.Request('apply_face',{'face_id':'builtin:telemetry'})
    server._execute(request)
    owner.lost.assert_called_once()
    assert not request.events.get_nowait()['ok']


def test_pending_face_choices_run_before_background_repair(tmp_path):
    stop=threading.Event();events=[]
    def apply_face(face_id):
        events.append(face_id)
        if face_id=='second':stop.set()
        return {'state':'ready'}
    owner=SimpleNamespace(apply_face=apply_face,tick=lambda:events.append('background'),
                          close=lambda **kwargs:None,performance=lambda:{},sensor_hub=None)
    server=service.ControlServer(session=owner,path=tmp_path/'private'/'control.sock')
    server.requests.put(service.Request('apply_face',{'face_id':'first'}))
    server.requests.put(service.Request('apply_face',{'face_id':'second'}))
    thread=threading.Thread(target=server.run,args=(stop,),kwargs={'power_off':False})
    thread.start();thread.join(3)
    assert not thread.is_alive()
    assert events==['first','second']


def test_long_operation_errors_fit_the_bounded_control_envelope():
    owner=Mock();owner.apply_face.side_effect=ValueError('💥'*70000)
    server=service.ControlServer(session=owner)
    request=service.Request('apply_face',{'face_id':'builtin:telemetry'})
    server._execute(request)
    event=request.events.get_nowait()
    assert len(event['error'])==service.MAX_ERROR_CHARS
    assert len(service._encode(event))<service.MAX_MESSAGE


@pytest.mark.parametrize('power_off',[None,False,True])
def test_shutdown_preservation_is_explicit_and_finishes_active_transfer(tmp_path,power_off):
    fake=FakeSession();server=service.ControlServer(fake,path=tmp_path/'run'/'control.sock')
    owner=threading.Thread(target=server.run);owner.start()
    try:
        assert server.ready.wait(3)
        with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as connection:
            connection.connect(str(server.path));connection.sendall(service._encode({'operation':'upload','params':{}}))
            assert fake.started.wait(2)
        client=service.ServiceClient(server.path)
        assert 'shutdown_keep_display' in client.request('ping')['capabilities']
        result=client.request('shutdown',**({} if power_off is None else {'power_off':power_off}))
        assert result==({'stopping':True} if power_off is None else {'stopping':True,'power_off':power_off})
        assert client.request('shutdown',power_off=not bool(power_off))['power_off'] is (power_off is not False)
        fake.close.assert_not_called()
        with pytest.raises(DeviceError,match='stopping'):client.request('brightness',level=10)
    finally:
        fake.release.set();server.request_stop.set();owner.join(4)
    assert not owner.is_alive() and fake.completed.is_set()
    fake.close.assert_called_once_with(power_off=power_off is not False)


@pytest.mark.parametrize('params',[{'power_off':0},{'power_off':'false'},{'keep_display':True}])
def test_invalid_shutdown_options_do_not_stop_owner(running_service,params):
    server,fake,_=running_service
    with pytest.raises(DeviceError,match='boolean'):service.ServiceClient(server.path).request('shutdown',**params)
    assert not server.request_stop.is_set()
    fake.close.assert_not_called()


def test_face_timings_separate_queue_wait_from_operation_and_report_profile():
    import time
    from types import SimpleNamespace
    fake=FakeSession();fake.dev=SimpleNamespace(last_overlay_profile='conservative')
    def apply(**params):
        time.sleep(.02)
        return {'state':'ready'}
    fake.apply_face=apply
    server=service.ControlServer(fake)
    request=service.Request('apply_face',{'face_id':'builtin:telemetry'})
    request.enqueued-=2
    server._execute(request)
    result=request.events.get()['result']['apply_timing']
    assert result['queue_ms']>=2000
    assert 20<=result['operation_ms']<result['queue_ms']
    assert result['transfer_profile']=='conservative'
