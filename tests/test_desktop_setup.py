import json
import shutil
import subprocess
import time
from unittest.mock import patch

import pytest

from lumi import diagnostics, gui_settings, installer
from lumi.storage import UnsupportedSchema


def test_preferences_preserve_extensions_and_reject_future_schema():
    assert not gui_settings.setup_seen()
    assert not gui_settings.CONFIG_FILE.exists()
    gui_settings.CONFIG_FILE.write_text('{"schema_version":1,"extension":{"a":1}}')
    gui_settings.finish_setup()
    assert gui_settings.setup_seen()
    assert json.loads(gui_settings.CONFIG_FILE.read_text())["extension"] == {"a": 1}
    gui_settings.CONFIG_FILE.write_text('{"schema_version":2,"setup_seen":true}')
    with pytest.raises(UnsupportedSchema):
        gui_settings.finish_setup()
    assert json.loads(gui_settings.CONFIG_FILE.read_text())["schema_version"] == 2


def test_desktop_data_directory_follows_xdg_and_ignores_relative_values(tmp_path):
    home = tmp_path / "home"
    assert installer.Paths.in_home(home, tmp_path / "data").desktop == tmp_path / "data/applications/lumi.desktop"
    assert installer.Paths.in_home(home, "relative").desktop == home / ".local/share/applications/lumi.desktop"


def test_desktop_entry_is_valid_and_launches_literal_path_without_a_shell(tmp_path):
    if not shutil.which("desktop-file-validate") or not shutil.which("gio"):
        pytest.skip("Requires desktop-file-utils and GLib's gio launcher")
    launcher = tmp_path / 'space $dollar %percent \\slash "quote `tick' / "lumi"
    launcher.parent.mkdir()
    output = tmp_path / "arguments.json"
    launcher.write_text("#!/usr/bin/python3\nimport json,sys\nfrom pathlib import Path\n"
                        f"Path({str(output)!r}).write_text(json.dumps(sys.argv[1:]))\n")
    launcher.chmod(0o755)
    desktop = tmp_path / "lumi.desktop"
    desktop.write_text(installer.desktop_entry(launcher))
    subprocess.run(["desktop-file-validate", str(desktop)], check=True, capture_output=True, text=True, timeout=5)
    subprocess.run(["gio", "launch", str(desktop)], check=True, capture_output=True, text=True, timeout=5)
    deadline = time.monotonic() + 3
    while not output.exists() and time.monotonic() < deadline:
        time.sleep(.01)
    assert json.loads(output.read_text()) == ["gui"]


@pytest.fixture
def setup_page(qt_app):
    from lumi.setup_ui import SetupPage
    page = SetupPage()
    try:
        yield page
    finally:
        page.shutdown()
        page.deleteLater()
        qt_app.processEvents()


def _finish(page, qt_app):
    page._future.result(timeout=3)
    page._poll()
    qt_app.processEvents()


def test_setup_checks_are_lazy_and_background_only(setup_page, qt_app):
    import threading
    owner_thread = threading.get_ident()
    threads = []

    def collect(**kwargs):
        threads.append(threading.get_ident())
        assert kwargs == {"desktop": True}
        return [diagnostics.Check("panel", "warning", "No panel", "Connect a supported panel.")]

    assert setup_page._future is None
    with patch.object(diagnostics, "collect_checks", side_effect=collect), patch("lumi.service.ensure_service") as start:
        setup_page.start_checks()
        _finish(setup_page, qt_app)
    assert threads and threads[0] != owner_thread
    assert "warning" in setup_page.summary.text()
    assert "Connect a supported panel." in setup_page.results.topLevelItem(0).text(2)
    start.assert_not_called()


def test_setup_report_and_refresh_show_current_results(setup_page, qt_app):
    from PySide6.QtWidgets import QApplication
    with patch.object(diagnostics, "collect_checks", return_value=[diagnostics.Check("ffmpeg", "error", "Missing", "Install ffmpeg.")]):
        setup_page.start_checks()
        _finish(setup_page, qt_app)
    assert "need attention" in setup_page.summary.text()
    setup_page.copy_report()
    assert json.loads(QApplication.clipboard().text())["ok"] is False
    with patch.object(diagnostics, "collect_checks", return_value=[]):
        setup_page.start_checks()
        _finish(setup_page, qt_app)
    assert "passed" in setup_page.summary.text()
    assert setup_page.results.topLevelItemCount() == 0


def test_closing_setup_during_checks_prevents_late_ui_updates(setup_page, qt_app):
    import threading
    release = threading.Event()
    def collect(**kwargs):
        release.wait(3)
        return []
    with patch.object(diagnostics, "collect_checks", side_effect=collect) as collect_mock:
        setup_page.start_checks()
        future = setup_page._future
        setup_page.start_checks()
        setup_page.shutdown()
        release.set()
        if not future.cancelled():
            future.result(timeout=3)
        setup_page._poll()
        assert not setup_page.copy_button.isEnabled()
        assert not setup_page._timer.isActive()
        assert collect_mock.call_count <= 1


def test_failed_setup_checks_have_an_actionable_error(setup_page, qt_app):
    with patch.object(diagnostics, "collect_checks", side_effect=RuntimeError("failure")):
        setup_page.start_checks()
        # The page consumes worker errors and turns them into a report.
        deadline = time.monotonic() + 3
        while not setup_page._future.done() and time.monotonic() < deadline:
            time.sleep(.01)
        setup_page._poll()
    assert "lumi doctor --desktop" in setup_page.results.topLevelItem(0).text(2)
    assert setup_page.refresh_button.isEnabled()


def test_first_launch_shows_setup_then_remembers_the_gallery(qt_app, tmp_path, monkeypatch):
    from lumi import overlay, service
    from lumi.gui import MainWindow
    monkeypatch.setattr(overlay, "STATE_DIR", tmp_path)
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    overlay.save_config({"enabled": False})
    status = {"state": "ready", "info": "Simulated panel", "brightness": 50, "playing": None}
    with patch.object(service, "ensure_service"), patch.object(service.ServiceClient, "request", return_value=status), \
            patch.object(diagnostics, "collect_checks", return_value=[]):
        first = MainWindow()
        try:
            assert first.tabs.currentWidget() is first.setup_page
            first.show()
            qt_app.processEvents()
            assert first._prog is None  # Background attach does not block setup.
            first.setup_page.open_faces.emit()
            assert first.tabs.currentWidget() is first.face_page
            assert gui_settings.setup_seen()
        finally:
            first.close()
            qt_app.processEvents()
        second = MainWindow()
        try:
            assert second.tabs.currentWidget() is second.face_page
            assert second.setup_page._future is None  # Hidden checks stay idle.
        finally:
            second.close()
            qt_app.processEvents()


def test_future_gui_preferences_are_rejected_before_threads(qt_app, tmp_path, monkeypatch):
    from lumi import overlay
    from lumi.gui import MainWindow
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    overlay.save_config({"enabled": False})
    gui_settings.CONFIG_FILE.write_text('{"schema_version":2}')
    with patch("lumi.gui.QThread") as thread:
        with pytest.raises(UnsupportedSchema):
            MainWindow()
    thread.assert_not_called()
