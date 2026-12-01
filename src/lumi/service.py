"""Versioned local control API. Only the service loop touches the panel.

Each connection carries one bounded JSON request and streamed progress followed
by a result. Disconnecting a client never cancels a partially sent operation.
"""
from __future__ import annotations

import fcntl
import errno
import json
import os
import queue
import signal
import stat
import socket
import socketserver
import subprocess
import sys
import threading
import time
from pathlib import Path

import serial

from lumi import DeviceError, __version__
from lumi.log import logger
from lumi.performance import count, measure, recording
from lumi.session import PanelSession
from lumi.sensor_hub import wire_snapshot
from lumi.usb import recoverable

API_VERSION = 1
HEALTH_IDENTITY = True
MAX_MESSAGE = 65536
MAX_ERROR_CHARS = 2048
MAX_UPLOAD_BYTES = 512 * 1024 * 1024
OPERATIONS = {"status", "connect", "brightness", "screen_on", "screen_off", "power_off",
              "library", "capacity", "play", "stop", "show_image", "upload", "delete",
              "configure_overlay", "apply_face", "performance"}


def control_path():
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    base = Path(runtime) if runtime else Path.home() / ".cache"
    return base / "lumi" / "control.sock"


def _encode(message):
    encoded = (json.dumps({"version": API_VERSION, **message}, allow_nan=False) + "\n").encode()
    if len(encoded) > MAX_MESSAGE:
        raise DeviceError("Control message is too large.")
    return encoded


class Request:
    def __init__(self, operation, params):
        self.operation, self.params = operation, dict(params)
        self.input_fd = None
        self.enqueued = time.perf_counter()
        self.events = queue.Queue(maxsize=128)

    def pin_upload(self):
        if self.operation != "upload" or "path" not in self.params:
            return
        path = self.params["path"]
        if not isinstance(path, str):
            raise ValueError("Upload path must be a file name.")
        try:
            self.input_fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC)
            info = os.fstat(self.input_fd)
            if not stat.S_ISREG(info.st_mode) or not 0 < info.st_size <= MAX_UPLOAD_BYTES:
                raise ValueError("Upload input must be a nonempty regular file of at most 512 MiB.")
            self.params["source_path"] = path
            self.params["path"] = f"/proc/self/fd/{self.input_fd}"
        except (OSError, ValueError) as exc:
            self.close()
            raise ValueError(f"Could not prepare upload input: {exc}") from exc

    def close(self):
        if self.input_fd is not None:
            descriptor, self.input_fd = self.input_fd, None
            os.close(descriptor)

    def publish(self, message):
        try:
            self.events.put_nowait(message)
        except queue.Full:
            # Keep progress bounded even if a client stops reading. The final
            # result always replaces an older event rather than being lost.
            try:
                self.events.get_nowait()
            except queue.Empty:
                pass
            self.events.put_nowait(message)


class _Handler(socketserver.StreamRequestHandler):
    def handle(self):
        self.connection.settimeout(5)
        request, accepted = None, False
        try:
            raw = self.rfile.readline(MAX_MESSAGE + 1)
            if len(raw) > MAX_MESSAGE or not raw.endswith(b"\n"):
                raise ValueError("Request is incomplete or too large.")
            message = json.loads(raw)
            if (not isinstance(message, dict) or type(message.get("version")) is not int
                    or message.get("version") != API_VERSION):
                raise ValueError("Unsupported control API version; update the client and service together.")
            operation = message.get("operation")
            params = message.get("params", {})
            if not isinstance(operation, str) or not isinstance(params, dict):
                raise ValueError("Invalid request.")
            if operation == "ping":
                self.wfile.write(_encode({"ok": True, "result": {"lumi_version": __version__, "pid": os.getpid(), "capabilities": ["shutdown_keep_display"]}}))
                return
            if operation == "metrics":
                self.wfile.write(_encode({"ok": True, "result": wire_snapshot(self.server.sensor_hub, params)}))
                return
            if operation == "performance":
                if params:
                    raise ValueError("Performance snapshots do not accept parameters.")
                self.wfile.write(_encode({"ok": True, "result": self.server.performance()}))
                return
            if operation == "shutdown":
                if set(params) - {'power_off'} or type(params.get('power_off', True)) is not bool:
                    raise ValueError('Shutdown accepts only a boolean power_off option.')
                with self.server.accept_lock:
                    if self.server.shutdown_power_off is None:
                        self.server.shutdown_power_off = params.get('power_off', True)
                    # Accepted shutdown remains effective if its client disconnects.
                    self.server.request_stop.set()
                    result = {'stopping': True}
                    if params:result['power_off'] = self.server.shutdown_power_off
                self.wfile.write(_encode({'ok': True, 'result': result}))
                self.wfile.flush()
                return
            if operation not in OPERATIONS:
                raise ValueError("Unknown operation.")
            request = Request(operation, params)
            request.pin_upload()
            try:
                with self.server.accept_lock:
                    if self.server.stopping.is_set() or self.server.request_stop.is_set():
                        raise ValueError("Panel service is stopping.")
                    self.server.requests.put_nowait(request)
                    accepted = True
            except queue.Full:
                raise ValueError("Panel operation queue is full; try again shortly.")
            while not self.server.stopping.is_set():
                try:
                    event = request.events.get(timeout=.2)
                except queue.Empty:
                    continue
                self.wfile.write(_encode(event))
                if "ok" in event:
                    return
        except (ValueError, TypeError, UnicodeError, DeviceError) as exc:
            try:
                self.wfile.write(_encode({"ok": False, "error": str(exc)[:MAX_ERROR_CHARS]}))
            except OSError:
                pass
        except (OSError, TimeoutError):
            # The service owns an accepted operation even if its caller exits.
            pass
        finally:
            if request is not None and not accepted:
                request.close()


class _SocketServer(socketserver.ThreadingMixIn, socketserver.UnixStreamServer):
    daemon_threads = True
    block_on_close = False
    request_queue_size = 16  # Match the bounded handler count during client bursts.

    def __init__(self, path, requests, stopping, request_stop):
        self.accept_lock = threading.Lock()
        self.sensor_hub = None
        self.shutdown_power_off = None
        self.requests, self.stopping, self.request_stop = requests, stopping, request_stop
        self.connections = threading.BoundedSemaphore(16)
        super().__init__(str(path), _Handler)

    def process_request(self, request, address):
        if not self.connections.acquire(blocking=False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, address)
        except Exception:
            self.connections.release()
            raise

    def process_request_thread(self, request, address):
        try:
            super().process_request_thread(request, address)
        finally:
            self.connections.release()


class ControlServer:
    def __init__(self, session=None, path=None):
        self.session = session if session is not None else PanelSession()
        self.path = Path(path) if path is not None else control_path()
        self.requests = queue.Queue(maxsize=32)
        self.stopping = threading.Event()
        self.request_stop = threading.Event()
        self.ready = threading.Event()

    def _execute(self, request):
        self.session.emit = lambda event, *args: request.publish({"event": event, "args": args})
        started = time.perf_counter()
        queue_ms = max(0., (started - request.enqueued) * 1000)
        try:
            recorder = getattr(self.session, "telemetry", None)
            with recording(recorder):
                if request.operation != "performance":
                    if recorder is not None:
                        recorder.duration("service.queue", queue_ms / 1000)
                    with measure("operation." + request.operation):
                        result = getattr(self.session, request.operation)(**request.params)
                else:
                    result = self.session.performance()
            if request.operation == 'apply_face' and isinstance(result, dict):
                timing = {'queue_ms': queue_ms, 'operation_ms': max(0., (time.perf_counter()-started)*1000)}
                profile = getattr(getattr(self.session, 'dev', None), 'last_overlay_profile', None)
                if result.get('state') == 'ready' and profile in ('responsive', 'conservative'):
                    timing['transfer_profile'] = profile
                    diagnostic = getattr(self.session.dev, 'last_overlay_diagnostics', None)
                    if isinstance(diagnostic, dict) and isinstance(diagnostic.get('reason'), str):
                        timing['fallback_reason'] = diagnostic['reason'][:80]
                result = {**result, 'apply_timing': timing}
            request.publish({"ok": True, "result": result})
        except Exception as exc:
            if isinstance(exc, serial.SerialException) or (isinstance(exc, OSError) and (recoverable(exc) or exc.errno == errno.EPROTO)):
                self.session.lost(exc)
            message = str(exc)[:MAX_ERROR_CHARS]
            request.publish({"ok": False, "error": message})
            logger.warning("Service operation %s failed: %s", request.operation, message)
        finally:
            self.session.emit = lambda event, *args: None
            request.close()

    def run(self, stop=None, power_off=True):
        stop = stop if stop is not None else threading.Event()
        self.path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        if self.path.parent.stat().st_uid != os.getuid() or self.path.parent.stat().st_mode & 0o077:
            raise DeviceError(f"Service directory must be owned by this user and private: {self.path.parent}")
        # Hold the lock for the entire session, before removing a stale socket
        # or opening hardware. A second service must leave the first untouched.
        with (self.path.parent / "service.lock").open("a") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as exc:
                raise DeviceError("A Lumi service already owns this control socket.") from exc
            self.path.unlink(missing_ok=True)
            server = _SocketServer(self.path, self.requests, self.stopping, self.request_stop)
            server.sensor_hub = getattr(self.session, "sensor_hub", None)
            # Recorder snapshots are thread-safe and contain no device I/O.
            # Keep monitoring available while the owner is writing to USB.
            server.performance = lambda: self.session.performance()
            self.path.chmod(0o600)
            thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": .1},
                                      name="lumi-control", daemon=True)
            thread.start()
            self.ready.set()
            try:
                while not stop.is_set() and not self.request_stop.is_set():
                    try:
                        request = self.requests.get(timeout=1.)
                    except queue.Empty:
                        request = None
                    if request is not None:
                        self._execute(request)
                        # Face application already rendered a fresh frame. Give the
                        # next foreground choice a queue turn before clock repair.
                        if request.operation == "apply_face":
                            continue
                    if not stop.is_set() and not self.request_stop.is_set() and self.requests.empty():
                        try:
                            with recording(getattr(self.session, "telemetry", None)):
                                count("service.loop_iterations")
                                with measure("service.tick"):
                                    self.session.tick()
                        except Exception as exc:
                            logger.warning("Panel update/reconnect failed: %s", exc)
            finally:
                with server.accept_lock:
                    self.stopping.set()
                    while True:
                        try:
                            self.requests.get_nowait().close()
                        except queue.Empty:
                            break
                server.shutdown()
                server.server_close()
                thread.join()
                try:
                    self.session.close(power_off=power_off and server.shutdown_power_off is not False)
                except OSError as exc:
                    logger.warning("Panel power-off during shutdown failed: %s", exc)
                finally:
                    self.path.unlink(missing_ok=True)


class ServiceClient:
    def __init__(self, path=None, timeout=300):
        self.path = Path(path) if path is not None else control_path()
        self.timeout = timeout

    def request(self, operation, callback=None, **params):
        message = _encode({"operation": operation, "params": params})
        if len(message) > MAX_MESSAGE:
            raise DeviceError("Control request is too large.")
        try:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
                connection.settimeout(self.timeout)
                connection.connect(str(self.path))
                connection.sendall(message)
                with connection.makefile("rb") as stream:
                    while True:
                        raw = stream.readline(MAX_MESSAGE + 1)
                        if not raw or len(raw) > MAX_MESSAGE:
                            raise DeviceError("Service disconnected or sent an invalid response. Check status before retrying.")
                        response = json.loads(raw)
                        if not isinstance(response, dict) or response.get("version") != API_VERSION:
                            raise DeviceError("Service API mismatch; update and restart the service.")
                        if "event" in response:
                            if callback:
                                callback(response["event"], *response.get("args", []))
                            continue
                        if not response.get("ok"):
                            raise DeviceError(response.get("error", "Service operation failed."))
                        return response.get("result")
        except socket.timeout as exc:
            raise DeviceError("Service request timed out; it may still be running. Check status before retrying.") from exc
        except (json.JSONDecodeError, UnicodeError) as exc:
            raise DeviceError("Service returned an invalid response.") from exc


def ensure_service():
    # Installers hold this only while switching versions/recovering. Keep new
    # clients from spawning an owner in the middle of that switch.
    activation = Path.home() / ".local/share/lumi/activation.lock"
    if activation.exists():
        with activation.open("r") as lock:
            fcntl.flock(lock, fcntl.LOCK_SH)
            _ensure_service()
    else:
        _ensure_service()


def _ensure_service():
    """Attach or start one service. Never stop a running service or retry writes."""
    client = ServiceClient(timeout=2)
    try:
        client.request("ping")
        return
    except (FileNotFoundError, ConnectionRefusedError):
        pass
    started = False
    try:
        result = subprocess.run(["systemctl", "--user", "start", "--no-block", "lumi.service"],
                                capture_output=True, text=True, timeout=5, check=False)
        started = result.returncode == 0
    except (OSError, subprocess.TimeoutExpired):
        pass
    if not started:
        log_dir = Path.home() / ".cache" / "lumi"
        log_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
        with (log_dir / "service.log").open("a") as log:
            subprocess.Popen([sys.executable, "-m", "lumi.cli", "daemon"], stdin=subprocess.DEVNULL,
                             stdout=log, stderr=log, start_new_session=True)
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        try:
            client.request("ping")
            return
        except (FileNotFoundError, ConnectionRefusedError):
            time.sleep(.1)
    raise DeviceError("Service control socket is unavailable. After upgrading, restart lumi.service; "
                      "otherwise check the user journal or ~/.cache/lumi/service.log.")


def run_service(device_options=None, idle_image=None, idle_rotate=0):
    stop = threading.Event()
    for signum in (signal.SIGINT, signal.SIGTERM):
        signal.signal(signum, lambda *_: stop.set())
    server = ControlServer(PanelSession(device_options, idle_image, idle_rotate))
    server.run(stop)
