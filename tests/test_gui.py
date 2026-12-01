from unittest.mock import patch

import pytest

from lumi import overlay, sensors


@pytest.fixture
def sensor_editor(qt_app, tmp_path, monkeypatch):
    from PySide6.QtWidgets import QMainWindow

    from lumi.gui import DeviceWorker, MainWindow

    monkeypatch.setattr(overlay, "STATE_DIR", tmp_path)
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    overlay.save_config(
        {
            "enabled": False,
            "layout": "sensors",
            "stats": {"gpu.temp": {"source": "temp.removed.gpu"}},
        }
    )
    source = sensors.Source()
    source.poll = lambda: {
        "cpu.freq.core0": (4200, "MHz", 0),
        "temp.gpu.edge": (50, "°C", 0.5),
    }
    monkeypatch.setattr(sensors, "default_sources", lambda: [source])
    monkeypatch.setattr(MainWindow, "_refresh_ov_preview", lambda self: None)
    window = MainWindow.__new__(MainWindow)
    QMainWindow.__init__(window)
    window.worker = DeviceWorker(size='2.1"')
    window.setCentralWidget(window._build_overlay_page())
    window._sensor_scan.result(timeout=5)
    window._finish_sensor_scan()
    try:
        yield window
    finally:
        window._closing = True
        window._ov_preview_timer.stop()
        if window._sensor_scan is not None:
            window._sensor_scan.result(timeout=5)
            window._finish_sensor_scan()
        window.deleteLater()
        qt_app.processEvents()


def test_sensor_controls_persist_and_layout_switch_keeps_settings(sensor_editor):
    from PySide6.QtGui import QColor

    controls = sensor_editor._stat_controls["cpu.freq"]
    controls.x.setValue(140)
    controls.y.setValue(320)
    controls.size.setValue(42)
    controls.opacity.setValue(45)
    controls.source.setCurrentIndex(controls.source.findData("cpu.freq.core0"))
    controls.unit.setCurrentText("GHz")
    with patch("lumi.gui.QColorDialog.getColor", return_value=QColor("#223344")):
        sensor_editor._choose_stat_color("cpu.freq", background=True)
    saved = overlay.load_config()["stats"]["cpu.freq"]
    assert (saved["x"], saved["y"], saved["size"]) == (140, 320, 42)
    assert saved["source"] == "cpu.freq.core0"
    assert saved["unit"] == "GHz"
    assert saved["background_color"] == "#223344"
    assert saved["background_opacity"] == 45
    assert saved["color"] == "#FFFFFF"
    sensor_editor.ov_preset.setCurrentIndex(sensor_editor.ov_preset.findData("clock"))
    assert sensor_editor.ov_stats.isHidden()
    assert overlay.load_config()["stats"]["cpu.freq"] == saved


def test_sensor_discovery_preserves_an_unavailable_selection(sensor_editor):
    controls = sensor_editor._stat_controls["gpu.temp"]
    assert controls.source.currentData() == "temp.removed.gpu"
    assert "unavailable" in controls.source.currentText()
    assert controls.source.findData("temp.gpu.edge") >= 0
    assert "fastest core" in sensor_editor._stat_controls["cpu.freq"].source.itemText(0)


def test_sensor_editor_does_not_overwrite_other_clients_settings(sensor_editor):
    overlay.set_enabled(True)
    overlay.set_stat_settings({"cpu.freq": {"x": 300}})
    controls = sensor_editor._stat_controls["cpu.freq"]
    controls.size.setValue(42)
    saved = overlay.load_config()
    assert saved["enabled"] is True
    assert saved["stats"]["cpu.freq"]["x"] == 300
    assert saved["stats"]["cpu.freq"]["size"] == 42


def test_newer_settings_are_rejected_before_worker_creation(qt_app, tmp_path, monkeypatch):
    from lumi.gui import MainWindow
    from lumi.storage import UnsupportedSchema
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    overlay.CONFIG_FILE.write_text('{"schema_version": 2}')
    with patch("lumi.gui.QThread") as thread:
        with pytest.raises(UnsupportedSchema):
            MainWindow()
    thread.assert_not_called()


def test_gui_detach_does_not_send_device_or_service_commands(qt_app):
    from unittest.mock import Mock
    from lumi.gui import DeviceWorker

    worker = DeviceWorker()
    worker.client = Mock()
    worker._status_timer = Mock()
    worker.release_panel()
    worker._status_timer.stop.assert_called_once()
    worker.client.request.assert_not_called()
    assert not hasattr(worker, "dev")


def test_gui_overlay_commands_only_use_service(qt_app):
    from unittest.mock import Mock
    from lumi.gui import DeviceWorker

    worker = DeviceWorker()
    worker._attached = True
    worker.client = Mock()
    worker.client.request.return_value = {"state": "ready", "info": "Ready", "brightness": 50}
    worker.set_overlay_enabled(False)
    worker.client.request.assert_called_once_with("configure_overlay", callback=worker._event, enabled=False)
    worker.client.reset_mock()
    worker.apply_overlay()
    worker.client.request.assert_called_once_with("configure_overlay", callback=worker._event, enabled=True)


def test_opening_and_closing_window_only_attaches_and_detaches(qt_app, tmp_path, monkeypatch):
    import threading
    import time
    from lumi import service
    from lumi.gui import MainWindow

    monkeypatch.setattr(overlay, "STATE_DIR", tmp_path)
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    overlay.save_config({"enabled": False, "layout": "clock"})
    monkeypatch.setattr(MainWindow, "_refresh_ov_preview", lambda self: None)
    connected = threading.Event()
    calls = []

    def request(operation, **params):
        calls.append(operation)
        if operation == "connect":
            connected.set()
        if operation == "library":
            return {"files": [], "capacity": []}
        return {"state": "ready", "info": "Test panel", "brightness": 50, "playing": None}

    with patch.object(service, "ensure_service"), \
            patch.object(service.ServiceClient, "request", side_effect=request), \
            patch("lumi.session.Device") as device, \
            patch("subprocess.run") as systemd:
        window = MainWindow()
        try:
            deadline = time.monotonic() + 3
            while not connected.is_set() and time.monotonic() < deadline:
                qt_app.processEvents()
                time.sleep(.01)
            assert connected.is_set()
        finally:
            window.close()
            qt_app.processEvents()
        device.assert_not_called()
        systemd.assert_not_called()
    assert calls == ["connect"]


def test_hidden_or_minimized_windows_pause_all_preview_timers(qt_app):
    from PySide6.QtWidgets import QMainWindow,QWidget,QTabWidget,QCheckBox,QVBoxLayout
    from PySide6.QtCore import QTimer
    from PySide6.QtGui import QPixmap
    from lumi.gui import MainWindow
    from lumi.preview import RoundPreview
    window=MainWindow.__new__(MainWindow);QMainWindow.__init__(window)
    window.tabs=QTabWidget();window.media_page=QWidget();window.overlay_page=QWidget()
    window.tabs.addTab(window.media_page,'Media');window.tabs.addTab(window.overlay_page,'Overlay')
    window.setCentralWidget(window.tabs)
    window.preview=RoundPreview();QVBoxLayout(window.media_page).addWidget(window.preview)
    window.overlay_cb=QCheckBox();window.overlay_cb.setChecked(True)
    window._ov_preview_timer=QTimer(window)
    window.preview._frames=[QPixmap(8,8),QPixmap(8,8)]
    window.preview._start_frame_timer(100)
    with patch.object(window.preview,'_render_overlay_pixmap'):
        try:
            window._sync_preview_activity()
            assert not window.preview._frame_timer.isActive()
            window.show();qt_app.processEvents()
            assert window.preview._frame_timer.isActive()
            assert window.preview._overlay_timer.isActive()
            window.showMinimized();qt_app.processEvents()
            assert not window.preview._frame_timer.isActive()
            assert not window.preview._overlay_timer.isActive()
            assert not window._ov_preview_timer.isActive()
            assert len(window.preview._frames)==2
            window.showNormal();qt_app.processEvents()
            assert window.preview._frame_timer.isActive()
            window.tabs.setCurrentWidget(window.overlay_page);window._sync_preview_activity()
            assert window._ov_preview_timer.isActive()
            assert not window.preview._frame_timer.isActive()
            window.hide();qt_app.processEvents()
            assert not window._ov_preview_timer.isActive()
        finally:
            window._closing=True;window.deleteLater();qt_app.processEvents()
