import json
import os
from pathlib import Path
import subprocess
from types import SimpleNamespace
from unittest.mock import Mock, patch

import pytest

from lumi import cli, diagnostics


@pytest.fixture
def system_tools(monkeypatch):
    monkeypatch.setattr(diagnostics.shutil, "which", lambda name: f"/usr/bin/{name}")
    runner = Mock(side_effect=lambda command: SimpleNamespace(
        returncode=0,
        stdout=" V..... libx264 H.264 encoder\n" if "ffmpeg" in command[0] else "ffprobe version test",
    ))
    monkeypatch.setattr(diagnostics, "_run", runner)
    return runner


def test_system_checks_fail_for_missing_media_tools(monkeypatch):
    monkeypatch.setattr(diagnostics.shutil, "which", lambda name: None)
    checks = {check.name: check for check in diagnostics.system_checks()}
    assert checks["ffmpeg"].status == checks["ffprobe"].status == "error"
    assert "distribution" in checks["ffmpeg"].remedy


@pytest.mark.parametrize("output", ["", " V..... libx264rgb RGB encoder\n"])
def test_system_checks_require_exact_libx264_encoder(system_tools, output):
    system_tools.side_effect = None
    system_tools.return_value = SimpleNamespace(returncode=0, stdout=output)
    checks = {check.name: check for check in diagnostics.system_checks()}
    assert checks["ffmpeg"].status == "error"
    assert "libx264" in checks["ffmpeg"].message


def test_system_checks_accept_working_tools(system_tools):
    assert all(check.status == "ok" for check in diagnostics.system_checks())


def test_system_checks_bound_unresponsive_tools(system_tools):
    system_tools.side_effect = subprocess.TimeoutExpired("ffmpeg", 5)
    checks = {check.name: check for check in diagnostics.system_checks()}
    assert checks["ffmpeg"].status == checks["ffprobe"].status == "error"


def test_missing_gui_is_optional_unless_desktop_requested(monkeypatch, system_tools):
    def import_module(name):
        if name == "PySide6.QtWidgets":
            raise ImportError("missing Qt")
        return object()

    monkeypatch.setattr(diagnostics.importlib, "import_module", import_module)
    assert diagnostics._module("PySide6.QtWidgets", "GUI", False).status == "warning"
    assert diagnostics._module("PySide6.QtWidgets", "GUI", True).status == "error"


def test_system_only_does_not_import_app_dependencies_or_enumerate_devices(system_tools):
    with patch.object(diagnostics, "_module") as modules, \
            patch.object(diagnostics, "device_checks") as devices, \
            patch.object(diagnostics, "service_check") as service:
        diagnostics.collect_checks(system_only=True)
    modules.assert_not_called()
    devices.assert_not_called()
    service.assert_not_called()


def test_device_diagnosis_never_opens_or_resets_panel(monkeypatch):
    ports = [SimpleNamespace(vid=0x1D6B, pid=0x0121, serial_number="20080411", device="/dev/ttyTEST"),
             SimpleNamespace(vid=0x1234, pid=0x5678, serial_number="other", device="/dev/ttyOTHER")]
    monkeypatch.setattr(diagnostics.os, "access", lambda path, mode: False)
    with patch("serial.tools.list_ports.comports", return_value=ports), \
            patch("serial.Serial") as serial_open, \
            patch("lumi.usb.reset_panel_usb") as reset:
        checks = diagnostics.device_checks()
    assert len(checks) == 1
    assert checks[0].status == "error"
    assert "99-lumi.rules" in checks[0].remedy
    serial_open.assert_not_called()
    reset.assert_not_called()


def test_absent_panel_is_warning():
    with patch("serial.tools.list_ports.comports", return_value=[]):
        assert diagnostics.device_checks()[0].status == "warning"


def test_service_query_failure_is_warning(monkeypatch, system_tools):
    from lumi import service
    monkeypatch.setattr(service.ServiceClient, "request", Mock(side_effect=FileNotFoundError()))
    system_tools.side_effect = subprocess.TimeoutExpired("systemctl", 5)
    assert diagnostics.service_check().status == "warning"


def test_diagnostics_accept_manual_owner_without_starting_systemd():
    from lumi import service
    with patch.object(service.ServiceClient, "request", return_value={"lumi_version": "test"}) as ping, \
            patch.object(diagnostics, "_run") as systemd:
        assert diagnostics.service_check().status == "ok"
    ping.assert_called_once_with("ping")
    systemd.assert_not_called()


@pytest.mark.parametrize("status, exit_code", [("error", 1), ("warning", 0), ("ok", 0)])
def test_doctor_json_and_cli_exit_codes(status, exit_code, capsys):
    checks = [diagnostics.Check("example", status, "Test result")]
    with patch.object(diagnostics, "collect_checks", return_value=checks) as collect:
        assert cli.main(["doctor", "--json", "--desktop", "--no-device"]) == exit_code
    collect.assert_called_once_with(desktop=True, include_devices=False)
    result = json.loads(capsys.readouterr().out)
    assert result["schema_version"] == 1
    assert result["ok"] is (exit_code == 0)
    assert result["checks"][0]["status"] == status


def test_cli_propagates_gui_failure():
    with patch.object(cli, "cmd_gui", return_value=3):
        assert cli.main(["gui"]) == 3


def test_installer_aborts_before_mutation_when_preflight_fails(tmp_path):
    fake_python = tmp_path / "python3"
    fake_python.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> "$LUMI_TEST_LOG"\nexit 1\n')
    fake_python.chmod(0o755)
    log = tmp_path / "calls"
    env = dict(os.environ, PATH=f"{tmp_path}:{os.environ['PATH']}", LUMI_TEST_LOG=str(log))
    installer = Path(__file__).resolve().parents[1] / "install.sh"
    result = subprocess.run(["bash", str(installer), "--no-daemon"], env=env,
                            capture_output=True, text=True, timeout=10)
    assert result.returncode == 1
    calls = log.read_text().splitlines()
    assert len(calls) == 1
    assert calls[0].endswith("src/lumi/diagnostics.py --system-only")
    assert "Installing Lumi" not in result.stdout


def test_installer_restores_active_service_if_stop_fails(tmp_path):
    fake_python = tmp_path / "python3"
    fake_python.write_text("#!/bin/sh\nexit 0\n")
    fake_python.chmod(0o755)
    fake_systemd = tmp_path / "systemctl"
    fake_systemd.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> "$LUMI_TEST_LOG"\n'
                           'case "$*" in *" stop "*) exit 1;; *) exit 0;; esac\n')
    fake_systemd.chmod(0o755)
    log = tmp_path / "service-calls"
    env = dict(os.environ, PATH=f"{tmp_path}:{os.environ['PATH']}", LUMI_TEST_LOG=str(log))
    installer = Path(__file__).resolve().parents[1] / "install.sh"
    result = subprocess.run(["bash", str(installer), "--no-daemon"], env=env,
                            capture_output=True, text=True, timeout=10)
    assert result.returncode == 1
    assert log.read_text().splitlines() == ["--user is-active -q lumi.service",
                                            "--user stop lumi.service", "--user start lumi.service"]
    assert "Installing Lumi" not in result.stdout
