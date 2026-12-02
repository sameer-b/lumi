"""Stage, activate, and roll back user installations without relocating venvs.

Uses only the standard library so install.sh can run this before Lumi exists.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
from dataclasses import dataclass
import errno
import fcntl
import importlib.util
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import uuid

if __package__:
    from .diagnostics import report, system_checks
    from .package_install import installation_context
else:
    from diagnostics import report, system_checks
    from package_install import installation_context


class InstallError(RuntimeError):
    pass


@dataclass
class Paths:
    root: Path
    launcher: Path
    unit: Path
    rule: Path = Path("/etc/udev/rules.d/99-lumi.rules")
    desktop_entry: Path = None

    @classmethod
    def in_home(cls, home, data_home=None):
        home = Path(home)
        data = Path(data_home) if data_home and Path(data_home).is_absolute() else home / ".local/share"
        return cls(home / ".local/share/lumi", home / ".local/bin/lumi",
                   home / ".config/systemd/user/lumi.service", desktop_entry=data / "applications/lumi.desktop")

    @property
    def desktop(self):
        return self.desktop_entry or self.launcher.parent.parent / "share/applications/lumi.desktop"

    @property
    def current(self):
        return self.root / "current"

    @property
    def previous(self):
        return self.root / "previous"

    @property
    def versions(self):
        return self.root / "versions"

    @property
    def journal(self):
        return self.root / "activation.json"


def _sync_directory(path):
    fd = os.open(str(path), os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def atomic_text(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, prefix=".lumi-", delete=False) as stream:
        temporary = Path(stream.name)
        try:
            stream.write(text)
            stream.flush()
            os.fsync(stream.fileno())
            os.replace(temporary, path)
            _sync_directory(path.parent)
        finally:
            temporary.unlink(missing_ok=True)


def atomic_link(path, target):
    path.parent.mkdir(parents=True, exist_ok=True)
    if target is None:
        path.unlink(missing_ok=True)
    else:
        temporary = path.with_name(f".lumi-{uuid.uuid4().hex}")
        try:
            temporary.symlink_to(target)
            os.replace(temporary, path)
        finally:
            temporary.unlink(missing_ok=True)
    _sync_directory(path.parent)


def desktop_entry(launcher):
    """Escape both Desktop Entry string values and Exec argument quoting.

    https://specifications.freedesktop.org/desktop-entry/latest-single/
    """
    command = str(launcher)
    if not Path(command).is_absolute() or "=" in command or any(ord(char) < 32 for char in command):
        raise InstallError("The desktop launcher needs an absolute path without control characters or '='.")
    command = command.replace("%", "%%")
    quoted = '"' + ''.join('\\' + char if char in '\\"`$' else char for char in command) + '"'
    quoted = quoted.replace('\\', '\\\\')
    # GLib looks up Exec's program before expanding %% in its name. Using env
    # as the executable also handles percent signs in a user's home directory.
    environment = shutil.which("env", path="/usr/bin:/bin")
    if environment is None:
        raise InstallError("The desktop launcher requires env (from coreutils).")
    return ("[Desktop Entry]\nType=Application\nVersion=1.0\nName=Lumi\n"
            "Comment=Customize your LCD panel with Faces, media, and sensors\n"
            f"Exec={environment} -- {quoted} gui\nIcon=video-display\nTerminal=false\n"
            "Categories=Utility;HardwareSettings;\nKeywords=LCD;cooler;display;sensors;\n"
            "X-Lumi-Managed=true\n")


@contextmanager
def file_lock(path, wait=False):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a+") as stream:
        try:
            fcntl.flock(stream, fcntl.LOCK_EX | (0 if wait else fcntl.LOCK_NB))
        except BlockingIOError as exc:
            raise InstallError("Another Lumi install or activation is in progress.") from exc
        yield


class Runtime:
    """OS integration, kept separate from the filesystem transaction for tests."""
    def __init__(self, paths):
        self.paths = paths

    @staticmethod
    def run(command, timeout=600, cwd=None):
        return subprocess.run([str(arg) for arg in command], check=True, timeout=timeout, cwd=cwd)

    @staticmethod
    def capture(command, cwd=None):
        return subprocess.run([str(arg) for arg in command], capture_output=True, text=True,
                              check=True, timeout=15, cwd=cwd).stdout.strip()

    def preflight(self):
        if report(system_checks()) != 0:
            raise InstallError("Install the missing system prerequisites, then retry.")
        if importlib.util.find_spec("venv") is None or importlib.util.find_spec("ensurepip") is None:
            raise InstallError("Python venv/ensurepip support is required (often python3-venv).")

    def stage(self, candidate, source):
        self.run([sys.executable, "-m", "venv", candidate], cwd=candidate.parent)
        self.run([candidate / "bin/python", "-m", "pip", "install", "--disable-pip-version-check",
                  f"{source.resolve()}[gui,sensors]"], cwd=candidate)

    def describe(self, environment):
        return json.loads(self.capture([environment / "bin/python", "-c",
            "import importlib.util,json,lumi; "
            "api=importlib.util.find_spec('lumi.service'); "
            "module=__import__('lumi.service',fromlist=['API_VERSION']) if api else None; "
            "print(json.dumps({'version':lumi.__version__,'control_api':bool(api),"
            "'pid_health':bool(getattr(module,'HEALTH_IDENTITY',False))}))"], cwd=environment))

    def verify(self, environment, new=False):
        self.run([environment / "bin/python", "-m", "pip", "check"], cwd=environment)
        self.run([environment / "bin/python", "-c", "from lumi import Device; from PySide6 import QtWidgets"], cwd=environment)
        if new:
            self.run([environment / "bin/python", "-m", "lumi.diagnostics", "--desktop", "--no-device"], cwd=environment)
        return self.describe(environment)

    @staticmethod
    def socket_path():
        return Path(os.environ.get("XDG_RUNTIME_DIR", str(Path.home() / ".cache"))) / "lumi/control.sock"

    def manual_owner_running(self):
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
            connection.settimeout(1)
            try:
                code = connection.connect_ex(str(self.socket_path()))
            except OSError:
                return True  # An uncertain owner must not be overwritten.
        return code not in (errno.ENOENT, errno.ECONNREFUSED)

    @staticmethod
    def service_running():
        try:
            return subprocess.run(["systemctl", "--user", "is-active", "-q", "lumi.service"],
                                  capture_output=True, timeout=5, check=False).returncode == 0
        except (OSError, subprocess.TimeoutExpired):
            return False

    def _owner_request(self, operation, params=None):
        # Standard library only: this installer also runs before dependencies exist.
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
            connection.settimeout(2)
            connection.connect(str(self.socket_path()))
            connection.sendall((json.dumps({'version': 1, 'operation': operation, 'params': params or {}})+'\n').encode())
            with connection.makefile('rb') as stream:
                raw = stream.readline(4097)
        if len(raw) > 4096 or not raw.endswith(b'\n'):
            raise ValueError('Invalid owner handoff reply.')
        reply = json.loads(raw)
        if (not isinstance(reply, dict) or reply.get('version') != 1 or reply.get('ok') is not True
                or not isinstance(reply.get('result'), dict)):
            raise ValueError('Owner handoff was not acknowledged.')
        return reply['result']

    def _request_display_handoff(self):
        try:
            pid = int(self.capture(['systemctl', '--user', 'show', '--property=MainPID', '--value', 'lumi.service']))
            if pid <= 0:return
            identity = self._owner_request('ping')
            if identity.get('pid') != pid or 'shutdown_keep_display' not in identity.get('capabilities', []):
                return  # Legacy/unrelated owners retain the ordinary systemd stop.
            reply = self._owner_request('shutdown', {'power_off': False})
            if reply.get('stopping') is True and reply.get('power_off') is False:
                print('Finishing the active transfer and handing off the display without powering it off …', flush=True)
        except (OSError, ValueError, TypeError, subprocess.SubprocessError):
            # Stop still waits for the current operation; never retry a mutation.
            pass

    def stop(self):
        self._request_display_handoff()
        self.run(["systemctl", "--user", "stop", "lumi.service"], timeout=310)
        if self.manual_owner_running():
            raise InstallError("Another panel owner is still running; stop it before activation.")

    def start(self):
        self.run(["systemctl", "--user", "start", "lumi.service"], timeout=15)

    def wait_healthy(self, environment, metadata):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            try:
                pid = int(self.capture(["systemctl", "--user", "show", "--property=MainPID",
                                        "--value", "lumi.service"]))
                argv = Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
                owner = Path(os.fsdecode(argv[0])).parent.parent.resolve()
                if pid > 0 and owner == environment.resolve() and self.service_running():
                    if not metadata.get("control_api"):
                        return  # Legacy owners predate the local control API.
                    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
                        connection.settimeout(1)
                        connection.connect(str(self.socket_path()))
                        connection.sendall(b'{"version":1,"operation":"ping","params":{}}\n')
                        with connection.makefile("rb") as stream:
                            response = json.loads(stream.readline(4096))
                    if (response.get("ok") and response.get("version") == 1
                            and (not metadata.get("pid_health") or response["result"].get("pid") == pid)):
                        return
            except (OSError, ValueError, KeyError, subprocess.SubprocessError):
                pass
            time.sleep(.2)
        raise InstallError("The selected version's service did not become healthy within 15 seconds.")

    def prepare_system(self, source, configure_daemon):
        rule = source / "99-lumi.rules"
        if not self.paths.rule.exists() or rule.read_bytes() != self.paths.rule.read_bytes():
            self.run(["sudo", "install", "-m", "0644", rule, self.paths.rule])
            self.run(["sudo", "udevadm", "control", "--reload-rules"])
            self.run(["sudo", "udevadm", "trigger"])
        if configure_daemon:
            # Complete privilege prompts while the working owner is still up.
            user = self.capture(["id", "-un"])
            if self.capture(["loginctl", "show-user", user, "--property=Linger", "--value"]) != "yes":
                self.run(["sudo", "loginctl", "enable-linger", user])
    def snapshot_setup(self):
        enabled = subprocess.run(["systemctl", "--user", "is-enabled", "-q", "lumi.service"],
                                 capture_output=True, timeout=5, check=False).returncode == 0
        unit = self.paths.unit
        return {"enabled": enabled, "link": os.readlink(unit) if unit.is_symlink() else None,
                "text": unit.read_text() if unit.exists() and not unit.is_symlink() else None}

    def configure_unit(self, template):
        command = str(self.paths.launcher).replace("\\", "\\\\").replace('"', '\\"').replace("%", "%%").replace("$", "$$")
        atomic_text(self.paths.unit, template.replace("ExecStart=lumi daemon", f'ExecStart="{command}" daemon'))
        self.run(["systemctl", "--user", "daemon-reload"])

    def restore_setup(self, snapshot):
        if not snapshot["enabled"] and (self.paths.unit.exists() or self.paths.unit.is_symlink()):
            self.run(["systemctl", "--user", "disable", "lumi.service"])
        if snapshot["link"] is not None:
            atomic_link(self.paths.unit, snapshot["link"])
        elif snapshot["text"] is not None:
            atomic_text(self.paths.unit, snapshot["text"])
        else:
            self.paths.unit.unlink(missing_ok=True)
        self.run(["systemctl", "--user", "daemon-reload"])
        if snapshot["enabled"]:
            self.run(["systemctl", "--user", "enable", "lumi.service"])

    def enable(self):
        self.run(["systemctl", "--user", "enable", "lumi.service"])


class Installation:
    def __init__(self, paths=None, runtime=None):
        self.paths = paths or Paths.in_home(Path.home(), os.environ.get("XDG_DATA_HOME"))
        self.runtime = runtime or Runtime(self.paths)

    def _managed(self, environment):
        environment = Path(environment).resolve()
        return environment == (self.paths.root / "venv").resolve() or environment.parent == self.paths.versions.resolve()

    def _pointer(self, path):
        if path.is_symlink():
            target = path.resolve()
            if not self._managed(target):
                raise InstallError(f"Unexpected installation target: {path}")
            return target
        if path.exists():
            raise InstallError(f"Expected an installation symlink, leaving this path untouched: {path}")
        return None

    def active(self):
        desktop_entry(self.paths.launcher)  # Validate before preparation/activation.
        self._desktop_snapshot()
        current = self._pointer(self.paths.current)
        if current is None and (self.paths.root / "venv/bin/lumi").is_file():
            current = self.paths.root / "venv"
        if self.paths.launcher.exists() or self.paths.launcher.is_symlink():
            if not self.paths.launcher.is_symlink() or not self._managed(self.paths.launcher.resolve().parent.parent):
                raise InstallError(f"Refusing to replace a launcher outside this Lumi installation: {self.paths.launcher}")
        return current

    def _desktop_snapshot(self):
        path = self.paths.desktop
        if path.is_symlink() or (path.exists() and (not path.is_file() or path.stat().st_size > 65536)):
            raise InstallError(f"Refusing to replace an unmanaged desktop entry: {path}")
        text = path.read_text() if path.exists() else None
        if text is not None and "X-Lumi-Managed=true" not in text.splitlines():
            raise InstallError(f"Refusing to replace an unmanaged desktop entry: {path}")
        return {"path": str(path), "text": text}

    def _snapshot(self, configure_daemon):
        running = self.runtime.service_running()
        if not running and self.runtime.manual_owner_running():
            raise InstallError("Stop the manually started owner with 'lumi service stop', then retry.")
        current = self.active()
        if running and current is None:
            raise InstallError("The active user service is outside this managed installation; stop it before installing.")
        previous = self._pointer(self.paths.previous)
        return {"schema_version": 1, "current": str(current) if current else None,
                "previous": str(previous) if previous else None,
                "launcher": os.readlink(self.paths.launcher) if self.paths.launcher.is_symlink() else None,
                "running": running, "start_requested": bool(configure_daemon),
                "desktop": self._desktop_snapshot(),
                "setup": self.runtime.snapshot_setup() if configure_daemon else None}

    def _restore(self, snapshot):
        # Cancel an activation's pending systemd restart before restoring links.
        errors = []
        if snapshot["running"] or snapshot["start_requested"]:
            try:
                self.runtime.stop()
            except Exception as exc:
                errors.append(str(exc))
        if snapshot.get("setup") is not None:
            try:
                self.runtime.restore_setup(snapshot["setup"])
            except Exception as exc:
                errors.append(str(exc))
        atomic_link(self.paths.current, snapshot["current"])
        atomic_link(self.paths.previous, snapshot["previous"])
        atomic_link(self.paths.launcher, snapshot["launcher"])
        if snapshot.get("desktop") is not None:
            if snapshot["desktop"]["text"] is None:
                self.paths.desktop.unlink(missing_ok=True)
                if self.paths.desktop.parent.exists():
                    _sync_directory(self.paths.desktop.parent)
            else:
                atomic_text(self.paths.desktop, snapshot["desktop"]["text"])
        if snapshot["running"]:
            if snapshot["current"] is None:
                raise InstallError("Recovery has no previous environment to restart.")
            old = Path(snapshot["current"])
            try:
                self.runtime.start()
                self.runtime.wait_healthy(old, self.runtime.describe(old))
            except Exception as exc:
                errors.append(str(exc))
        if errors:
            raise InstallError("; ".join(errors))

    def recover(self):
        if not self.paths.journal.exists():
            return False
        snapshot = json.loads(self.paths.journal.read_text())
        if (not isinstance(snapshot, dict) or snapshot.get("schema_version") != 1
                or not {"current", "previous", "launcher", "running", "start_requested"} <= snapshot.keys()
                or type(snapshot["running"]) is not bool or type(snapshot["start_requested"]) is not bool):
            raise InstallError("Unsupported activation journal; leave it in place for recovery.")
        for name in ("current", "previous"):
            if snapshot.get(name) is not None and (not isinstance(snapshot[name], str) or not self._managed(snapshot[name])):
                raise InstallError("Activation journal contains an unmanaged environment.")
        setup = snapshot.get("setup")
        desktop = snapshot.get("desktop")
        if desktop is not None and (not isinstance(desktop, dict) or set(desktop) != {"path", "text"}
                or desktop["path"] != str(self.paths.desktop)
                or (desktop["text"] is not None and (not isinstance(desktop["text"], str)
                    or len(desktop["text"]) > 65536 or "X-Lumi-Managed=true" not in desktop["text"].splitlines()))):
            raise InstallError("Invalid desktop entry in activation journal; use the same XDG_DATA_HOME as the interrupted install.")
        if setup is not None and (not isinstance(setup, dict)
                or set(setup) != {"enabled", "link", "text"} or type(setup["enabled"]) is not bool
                or any(setup[name] is not None and not isinstance(setup[name], str) for name in ("link", "text"))):
            raise InstallError("Invalid service setup in activation journal.")
        launcher = snapshot["launcher"]
        if launcher is not None:
            if not isinstance(launcher, str):
                raise InstallError("Invalid launcher in activation journal.")
            target = Path(launcher)
            target = target if target.is_absolute() else self.paths.launcher.parent / target
            if target.name != "lumi" or target.parent.name != "bin" or not self._managed(target.parent.parent):
                raise InstallError("Activation journal contains an unmanaged launcher.")
        self._restore(snapshot)
        self.paths.journal.unlink()
        _sync_directory(self.paths.root)
        return True

    def _activate(self, target, metadata, configure_daemon=False, unit_template=None):
        snapshot = self._snapshot(configure_daemon)
        atomic_text(self.paths.journal, json.dumps(snapshot))
        try:
            if snapshot["running"]:
                self.runtime.stop()
            if configure_daemon:
                self.runtime.configure_unit(unit_template)
            atomic_link(self.paths.current, target)
            atomic_link(self.paths.launcher, self.paths.current / "bin/lumi")
            atomic_text(self.paths.desktop, desktop_entry(self.paths.launcher))
            if snapshot["running"] or configure_daemon:
                self.runtime.start()
                self.runtime.wait_healthy(target, metadata)
            if configure_daemon:
                self.runtime.enable()
            atomic_link(self.paths.previous, snapshot["current"])
            self.paths.journal.unlink()
            _sync_directory(self.paths.root)
        except BaseException as exc:
            try:
                self._restore(snapshot)
                self.paths.journal.unlink(missing_ok=True)
                _sync_directory(self.paths.root)
            except BaseException as recovery_error:
                raise InstallError(f"Activation failed ({exc}); automatic recovery also failed ({recovery_error}). "
                                   "Previous environments are intact. Retry with ./install.sh --rollback; "
                                   f"recovery details are in {self.paths.journal}.") from exc
            raise

    def install(self, source, configure_daemon=False):
        self.runtime.preflight()
        with file_lock(self.paths.root / "install.lock"):
            with file_lock(self.paths.root / "activation.lock", wait=True):
                self.recover()
                self.active()  # Reject unrelated launchers before downloading anything.
            # Hold the install lock through preparation; clients only wait during activation.
            self.paths.versions.mkdir(parents=True, exist_ok=True)
            candidate = (self.paths.versions / f"{time.strftime('%Y%m%dT%H%M%S')}-{uuid.uuid4().hex[:12]}").resolve()
            try:
                print(f"Preparing Lumi in {candidate} …", flush=True)
                self.runtime.stage(candidate, Path(source))
                metadata = self.runtime.verify(candidate, new=True)
                atomic_text(candidate / "lumi-install.json", json.dumps({"schema_version": 1, **metadata}))
                self.runtime.prepare_system(Path(source), configure_daemon)
                template = (Path(source) / "lumi.service").read_text() if configure_daemon else None
                with file_lock(self.paths.root / "activation.lock", wait=True):
                    self._activate(candidate, metadata, configure_daemon, template)
                return candidate
            except BaseException:
                # Never remove a selected or potentially running environment.
                if not self.paths.journal.exists() and self.paths.current.resolve() != candidate:
                    shutil.rmtree(candidate, ignore_errors=True)
                raise

    def rollback(self):
        with file_lock(self.paths.root / "install.lock"), file_lock(self.paths.root / "activation.lock", wait=True):
            if self.recover():
                return self.active()
            previous = self._pointer(self.paths.previous)
            if previous is None:
                raise InstallError("No previous Lumi installation is available for rollback.")
            metadata = self.runtime.verify(previous)
            self._activate(previous, metadata)
            return previous


def main(argv=None):
    parser = argparse.ArgumentParser(description="Install Lumi with staged activation and rollback.")
    parser.add_argument("--no-daemon", action="store_true", help="Skip setup of a new user service")
    parser.add_argument("--rollback", action="store_true", help="Restore the previous installed environment")
    args = parser.parse_args(argv)
    try:
        reason = installation_context().private_installer_error()
        if reason:
            raise InstallError(reason)
        installation = Installation()
        if args.rollback:
            target = installation.rollback()
            print(f"Restored Lumi from {target}")
        else:
            configure = False
            if not args.no_daemon and sys.stdin.isatty():
                configure = input("Enable the user daemon for boot/shutdown integration? [y/N] ").strip().lower() == "y"
            target = installation.install(Path(__file__).resolve().parents[2], configure)
            print(f"Installed Lumi at {target}. Open Lumi from the app menu or run lumi gui. "
                  "Use lumi rollback to restore the previous version.")
        return 0
    except (InstallError, OSError, ValueError, subprocess.SubprocessError) as exc:
        print(f"Lumi installation: {exc}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print("Lumi installation interrupted.", file=sys.stderr)
        return 130


if __name__ == "__main__":
    sys.exit(main())
