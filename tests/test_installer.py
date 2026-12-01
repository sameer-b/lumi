import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
from unittest.mock import Mock, patch

import pytest

from lumi.installer import Installation, InstallError, Paths, Runtime, atomic_link, atomic_text, file_lock
from lumi import installer


class FakeRuntime:
    def __init__(self, paths):
        self.paths = paths
        self.calls = []
        self.running = False
        self.manual = False
        self.failure = None
        self.health_failure = False
        self.old = None
        self.metadata = {"version": "test", "control_api": True, "pid_health": True}

    def _call(self, name):
        self.calls.append(name)
        if self.failure == name:
            raise InstallError(f"simulated {name} failure")

    def preflight(self):
        self._call("preflight")

    def stage(self, candidate, source):
        self._call("stage")
        # Assert old selection/service remain untouched throughout preparation.
        if self.old:
            assert self.paths.launcher.resolve() == self.old / "bin/lumi"
        for name in ("python", "lumi"):
            target = candidate / "bin" / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text("simulated executable")

    def verify(self, candidate, new=False):
        self._call("verify")
        return self.metadata

    def describe(self, environment):
        return self.metadata

    def prepare_system(self, source, configure_daemon):
        self._call("prepare")

    def service_running(self):
        return self.running

    def manual_owner_running(self):
        return self.manual

    def snapshot_setup(self):
        return {"enabled": False, "link": None, "text": "old unit"}

    def configure_unit(self, template):
        self._call("configure")

    def restore_setup(self, snapshot):
        self._call("restore_setup")

    def stop(self):
        self._call("stop")
        self.running = False

    def start(self):
        self._call("start")
        self.running = True

    def wait_healthy(self, candidate, metadata):
        self._call("health")
        if self.health_failure and candidate != self.old:
            raise InstallError("simulated unhealthy candidate")

    def enable(self):
        self._call("enable")


@pytest.fixture
def install_state(tmp_path):
    paths = Paths.in_home(tmp_path / "home with spaces")
    runtime = FakeRuntime(paths)
    manager = Installation(paths, runtime)
    source = tmp_path / "source"
    source.mkdir()
    (source / "lumi.service").write_text("[Service]\nExecStart=lumi daemon\n")
    return manager, runtime, paths, source


def legacy_install(paths, runtime):
    legacy = paths.root / "venv"
    (legacy / "bin").mkdir(parents=True)
    (legacy / "bin/lumi").write_text(f"#!{legacy}/bin/python\n")
    (legacy / "bin/python").write_text("original python")
    atomic_link(paths.launcher, legacy / "bin/lumi")
    runtime.old = legacy
    return legacy


def test_fresh_install_only_selects_verified_candidate(install_state):
    manager, runtime, paths, source = install_state
    candidate = manager.install(source)
    assert paths.current.resolve() == candidate
    assert paths.launcher.resolve() == candidate / "bin/lumi"
    assert not paths.previous.exists()
    assert not paths.journal.exists()
    assert runtime.calls == ["preflight", "stage", "verify", "prepare"]
    assert paths.desktop.read_text() == installer.desktop_entry(paths.launcher)


def test_legacy_migration_preserves_absolute_venv_paths_and_settings(install_state):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    original = (legacy / "bin/lumi").read_bytes()
    state = paths.root / "media" / "clip.mp4"
    state.parent.mkdir()
    state.write_bytes(b"user media")
    candidate = manager.install(source)
    assert paths.previous.resolve() == legacy
    assert (legacy / "bin/lumi").read_bytes() == original
    assert state.read_bytes() == b"user media"
    assert candidate != legacy


@pytest.mark.parametrize("symlink", [False, True])
def test_unmanaged_desktop_entry_is_never_replaced(install_state, symlink):
    manager, runtime, paths, source = install_state
    paths.desktop.parent.mkdir(parents=True)
    if symlink:
        other = source / "other.desktop"
        other.write_text("X-Lumi-Managed=true\n")
        paths.desktop.symlink_to(other)
    else:
        paths.desktop.write_text("Another application\n")
    with pytest.raises(InstallError, match="unmanaged desktop"):
        manager.install(source)
    assert "stage" not in runtime.calls
    assert paths.desktop.is_symlink() if symlink else paths.desktop.read_text() == "Another application\n"


@pytest.mark.parametrize("existing", [False, True])
def test_failed_activation_restores_desktop_registration(install_state, existing):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    original = "[Desktop Entry]\nName=Previous Lumi\nX-Lumi-Managed=true\n"
    if existing:
        atomic_text(paths.desktop, original)
    runtime.running = True
    runtime.health_failure = True
    with pytest.raises(InstallError, match="unhealthy"):
        manager.install(source)
    assert paths.current.resolve() == legacy
    if existing:
        assert paths.desktop.read_text() == original
    else:
        assert not paths.desktop.exists()


def test_desktop_entry_write_failure_restores_the_working_install(install_state, monkeypatch):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    write = installer.atomic_text

    def fail_desktop(path, text):
        if path == paths.desktop:
            raise OSError("Desktop directory is read-only")
        write(path, text)

    monkeypatch.setattr(installer, "atomic_text", fail_desktop)
    with pytest.raises(OSError, match="read-only"):
        manager.install(source)
    assert paths.current.resolve() == legacy
    assert not paths.journal.exists()


def test_interrupted_activation_restores_the_desktop_entry(install_state):
    manager, runtime, paths, source = install_state
    legacy_install(paths, runtime)
    previous = "[Desktop Entry]\nName=Previous Lumi\nX-Lumi-Managed=true\n"
    atomic_text(paths.desktop, previous)
    snapshot = manager._snapshot(False)
    atomic_text(paths.journal, json.dumps(snapshot))
    atomic_text(paths.desktop, installer.desktop_entry(paths.launcher))
    assert manager.recover()
    assert paths.desktop.read_text() == previous


def test_recovery_refuses_a_changed_desktop_directory(install_state):
    manager, runtime, paths, source = install_state
    legacy_install(paths, runtime)
    snapshot = manager._snapshot(False)
    atomic_text(paths.journal, json.dumps(snapshot))
    paths.desktop_entry = source / "another-data-home/applications/lumi.desktop"
    with pytest.raises(InstallError, match="XDG_DATA_HOME"):
        manager.recover()
    assert paths.journal.exists()
    assert not paths.desktop.exists()


@pytest.mark.parametrize("failure", ["preflight", "stage", "verify", "prepare"])
def test_preparation_failure_preserves_working_installation_and_owner(install_state, failure):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    runtime.running = True
    runtime.failure = failure
    with pytest.raises(InstallError, match=failure):
        manager.install(source)
    assert paths.launcher.resolve() == legacy / "bin/lumi"
    assert runtime.running
    assert "stop" not in runtime.calls
    assert not paths.journal.exists()
    assert list(paths.versions.glob("*")) == []


def test_running_owner_only_restarts_after_candidate_validation(install_state):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    runtime.running = True
    candidate = manager.install(source)
    assert runtime.calls == ["preflight", "stage", "verify", "prepare", "stop", "start", "health"]
    assert paths.current.resolve() == candidate
    assert paths.previous.resolve() == legacy
    assert runtime.running


def test_failed_startup_restores_previous_selection_and_service(install_state):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    runtime.running = True
    runtime.health_failure = True
    with pytest.raises(InstallError, match="unhealthy candidate"):
        manager.install(source)
    assert paths.current.resolve() == legacy
    assert paths.launcher.resolve() == legacy / "bin/lumi"
    assert runtime.running
    assert not paths.journal.exists()
    assert list(paths.versions.iterdir()) == []
    assert runtime.calls[-4:] == ["health", "stop", "start", "health"]


def test_failed_first_install_removes_new_selection(install_state):
    manager, runtime, paths, source = install_state
    runtime.health_failure = True
    with pytest.raises(InstallError, match="unhealthy candidate"):
        manager.install(source, configure_daemon=True)
    assert not paths.current.is_symlink()
    assert not paths.launcher.is_symlink()
    assert not runtime.running
    assert list(paths.versions.iterdir()) == []


def test_failed_later_upgrade_preserves_both_previous_targets(install_state):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    current = manager.install(source)
    runtime.old = current
    runtime.running = True
    runtime.health_failure = True
    with pytest.raises(InstallError, match="unhealthy candidate"):
        manager.install(source)
    assert paths.current.resolve() == current
    assert paths.previous.resolve() == legacy
    assert list(paths.versions.iterdir()) == [current]


def test_failed_launcher_switch_restores_both_links(install_state, monkeypatch):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    real_link = atomic_link

    def fail_promotion(path, target):
        if path == paths.launcher and target == paths.current / "bin/lumi":
            raise OSError("simulated replace failure")
        real_link(path, target)

    monkeypatch.setattr(installer, "atomic_link", fail_promotion)
    with pytest.raises(OSError, match="replace failure"):
        manager.install(source)
    assert paths.current.resolve() == legacy
    assert paths.launcher.resolve() == legacy / "bin/lumi"
    assert not paths.journal.exists()


def test_explicit_rollback_can_toggle_between_two_valid_environments(install_state):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    current = manager.install(source)
    assert manager.rollback() == legacy
    assert paths.previous.resolve() == current
    assert paths.launcher.resolve() == legacy / "bin/lumi"
    assert manager.rollback() == current
    assert paths.previous.resolve() == legacy


def test_missing_rollback_target_leaves_current_untouched(install_state):
    manager, runtime, paths, source = install_state
    candidate = manager.install(source)
    with pytest.raises(InstallError, match="No previous"):
        manager.rollback()
    assert paths.current.resolve() == candidate


def test_broken_rollback_target_is_verified_before_switch(install_state):
    manager, runtime, paths, source = install_state
    legacy_install(paths, runtime)
    candidate = manager.install(source)
    runtime.failure = "verify"
    with pytest.raises(InstallError, match="verify"):
        manager.rollback()
    assert paths.current.resolve() == candidate


def test_manual_owner_is_not_stopped_or_overwritten(install_state):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    runtime.manual = True
    with pytest.raises(InstallError, match="manually started"):
        manager.install(source)
    assert paths.launcher.resolve() == legacy / "bin/lumi"
    assert "stop" not in runtime.calls


def test_unrelated_launcher_is_never_replaced(install_state):
    manager, runtime, paths, source = install_state
    paths.launcher.parent.mkdir(parents=True)
    paths.launcher.write_text("another application")
    with pytest.raises(InstallError, match="Refusing to replace"):
        manager.install(source)
    assert paths.launcher.read_text() == "another application"
    assert "stage" not in runtime.calls


def test_duplicate_installation_is_rejected_before_staging(install_state):
    manager, runtime, paths, source = install_state
    with file_lock(paths.root / "install.lock"):
        with pytest.raises(InstallError, match="in progress"):
            manager.install(source)
    assert "stage" not in runtime.calls


def test_failed_service_recovery_keeps_journal_and_environments_for_retry(install_state):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    runtime.running = True
    runtime.failure = "start"
    with pytest.raises(InstallError, match="automatic recovery also failed"):
        manager.install(source)
    assert paths.journal.exists()
    assert paths.launcher.resolve() == legacy / "bin/lumi"
    assert len(list(paths.versions.iterdir())) == 1
    runtime.failure = None
    assert manager.rollback() == legacy
    assert not paths.journal.exists()
    assert runtime.running


def test_interrupted_activation_is_recovered_from_journal(install_state):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    snapshot = manager._snapshot(False)
    candidate = paths.versions / "interrupted"
    candidate.mkdir(parents=True)
    atomic_text(paths.journal, json.dumps(snapshot))
    atomic_link(paths.current, candidate)
    atomic_link(paths.launcher, paths.current / "bin/lumi")
    assert manager.rollback() == legacy
    assert paths.launcher.resolve() == legacy / "bin/lumi"
    assert not paths.journal.exists()


def test_failed_enable_restores_service_configuration(install_state):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    runtime.failure = "enable"
    with pytest.raises(InstallError, match="enable"):
        manager.install(source, configure_daemon=True)
    assert "restore_setup" in runtime.calls
    assert paths.launcher.resolve() == legacy / "bin/lumi"
    assert not runtime.running


def test_keyboard_interrupt_during_activation_restores_links(install_state):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    runtime.running = True
    original = runtime.wait_healthy

    def interrupted(candidate, metadata):
        if candidate != legacy:
            raise KeyboardInterrupt()
        original(candidate, metadata)

    runtime.wait_healthy = interrupted
    with pytest.raises(KeyboardInterrupt):
        manager.install(source)
    assert paths.launcher.resolve() == legacy / "bin/lumi"
    assert runtime.running
    assert not paths.journal.exists()


@pytest.mark.parametrize("snapshot", [[], {"schema_version": 999}, {
    "schema_version": 1, "current": "/unrelated/environment", "previous": None,
    "launcher": None, "running": False, "start_requested": False,
}])
def test_invalid_recovery_record_is_not_applied(install_state, snapshot):
    manager, runtime, paths, source = install_state
    legacy = legacy_install(paths, runtime)
    atomic_text(paths.journal, json.dumps(snapshot))
    with pytest.raises(InstallError):
        manager.rollback()
    assert paths.journal.exists()
    assert paths.launcher.resolve() == legacy / "bin/lumi"


def test_real_staged_installation_and_rollback(tmp_path, monkeypatch):
    wheel = os.environ.get("LUMI_TEST_WHEEL")
    if not wheel:
        pytest.skip("Set LUMI_TEST_WHEEL to run the real installed-wheel upgrade smoke test.")

    class SmokeRuntime(Runtime):
        def stage(self, candidate, source):
            self.run([sys.executable, "-m", "venv", candidate], cwd=candidate.parent)
            self.run([candidate / "bin/python", "-m", "pip", "install", "--disable-pip-version-check",
                      f"{wheel}[gui,sensors]"], cwd=candidate)

        def prepare_system(self, source, configure_daemon):
            pass

        def service_running(self):
            return False

        def manual_owner_running(self):
            return False

    paths = Paths.in_home(tmp_path / "prefix with spaces")
    shadow = tmp_path / "shadow"
    shadow.mkdir()
    for module in ("lumi", "pip", "venv"):
        (shadow / f"{module}.py").write_text("raise RuntimeError('Validation imported from the caller directory')\n")
    monkeypatch.chdir(shadow)
    manager = Installation(paths, SmokeRuntime(paths))
    first = manager.install(tmp_path)
    second = manager.install(tmp_path)
    assert first != second
    assert paths.previous.resolve() == first
    manager.rollback()
    assert paths.current.resolve() == first
    subprocess.run([str(paths.launcher), "--help"], check=True, timeout=15)
    assert (first / "bin/python").exists() and (second / "bin/python").exists()
    shutil.rmtree(paths.root)  # The smoke test leaves no Qt environments behind.


@pytest.mark.parametrize("response_pid, owner_matches, healthy", [(123, True, True), (999, True, False), (123, False, False)])
def test_startup_health_belongs_to_selected_environment_and_process(install_state, response_pid, owner_matches, healthy):
    manager, _, paths, _ = install_state
    runtime = Runtime(paths)
    target = paths.versions / "selected"
    owner = target if owner_matches else paths.versions / "different"
    connection = Mock()
    connection.__enter__ = Mock(return_value=connection)
    connection.__exit__ = Mock(return_value=False)
    stream = Mock()
    stream.__enter__ = Mock(return_value=stream)
    stream.__exit__ = Mock(return_value=False)
    connection.makefile.return_value = stream
    stream.readline.return_value = json.dumps({"ok": True, "version": 1, "result": {"pid": response_pid}}).encode()
    with patch.object(runtime, "capture", return_value="123"), \
            patch.object(runtime, "service_running", return_value=True), \
            patch.object(Path, "read_bytes", return_value=f"{owner}/bin/python\0-m\0lumi.cli".encode()), \
            patch.object(installer.socket, "socket", return_value=connection), \
            patch.object(installer.time, "monotonic", side_effect=[0, 0, 20]), \
            patch.object(installer.time, "sleep"):
        if healthy:
            runtime.wait_healthy(target, {"control_api": True, "pid_health": True})
        else:
            with pytest.raises(InstallError, match="did not become healthy"):
                runtime.wait_healthy(target, {"control_api": True, "pid_health": True})


def test_new_clients_wait_until_activation_finishes(tmp_path, monkeypatch):
    from lumi import service
    home = tmp_path / "home"
    monkeypatch.setattr(Path, "home", classmethod(lambda cls: home))
    activation = home / ".local/share/lumi/activation.lock"
    entered = threading.Event()
    finished = threading.Event()

    def attach():
        entered.set()
        service.ensure_service()
        finished.set()

    with patch.object(service, "_ensure_service") as ensure:
        with file_lock(activation):
            worker = threading.Thread(target=attach)
            worker.start()
            assert entered.wait(1)
            assert not finished.wait(.05)
        worker.join(2)
    assert finished.is_set()
    ensure.assert_called_once()


def test_preparation_does_not_block_new_clients(install_state):
    import fcntl
    manager, runtime, paths, source = install_state
    stage = runtime.stage

    def stage_while_reading_lock(candidate, source):
        with (paths.root / "activation.lock").open("r") as lock:
            fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
            stage(candidate, source)

    runtime.stage = stage_while_reading_lock
    manager.install(source)


@pytest.mark.parametrize('identity, expected', [
    ({'pid':123,'capabilities':['shutdown_keep_display']}, True),
    ({'pid':999,'capabilities':['shutdown_keep_display']}, False),
    ({'pid':123}, False),
])
def test_stop_only_requests_handoff_from_capable_systemd_owner(tmp_path,identity,expected):
    runtime=Runtime(Paths.in_home(tmp_path/'home'))
    with patch.object(runtime,'capture',return_value='123'), \
         patch.object(runtime,'_owner_request',side_effect=[identity,{'stopping':True,'power_off':False}]) as request, \
         patch.object(runtime,'run') as run, \
         patch.object(runtime,'manual_owner_running',return_value=False):
        runtime.stop()
    assert request.call_args_list[0].args==('ping',)
    assert request.call_count==(2 if expected else 1)
    if expected:assert request.call_args_list[1].args==('shutdown',{'power_off':False})
    run.assert_called_once_with(['systemctl','--user','stop','lumi.service'],timeout=310)


def test_failed_handoff_is_not_retried_and_ordinary_stop_still_runs(tmp_path):
    runtime=Runtime(Paths.in_home(tmp_path/'home'))
    with patch.object(runtime,'capture',return_value='123'), \
         patch.object(runtime,'_owner_request',side_effect=[{'pid':123,'capabilities':['shutdown_keep_display']},TimeoutError()]) as request, \
         patch.object(runtime,'run') as run, \
         patch.object(runtime,'manual_owner_running',return_value=False):
        runtime.stop()
    assert request.call_count==2
    run.assert_called_once()
