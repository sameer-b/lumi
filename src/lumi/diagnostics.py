"""Read-only installation checks. Never opens, wakes, or resets a panel.

This module also runs directly from a source archive before dependencies exist:
``python3 src/lumi/diagnostics.py --system-only``.
"""
from __future__ import annotations

import argparse
import importlib
import json
import os
import platform
import shutil
import subprocess
import sys
from dataclasses import asdict, dataclass

if __package__:
    from .package_install import installation_context
else:
    from package_install import installation_context


@dataclass
class Check:
    name: str
    status: str
    message: str
    remedy: str = ""


def _run(command):
    return subprocess.run(command, capture_output=True, text=True, timeout=5, check=False)


def _module(name, label, required):
    try:
        importlib.import_module(name)
        return Check(label, "ok", "Available")
    except Exception as exc:
        return Check(label, "error" if required else "warning",
                     f"Unavailable ({type(exc).__name__})",
                     installation_context().dependency_remedy())


def system_checks():
    """Checks that are meaningful before creating or changing an installation."""
    checks = [
        Check("platform", "ok" if sys.platform == "linux" else "error", platform.system(),
              "Lumi currently supports Linux." if sys.platform != "linux" else ""),
        Check("python", "ok" if sys.version_info >= (3, 9) else "error", platform.python_version(),
              "Install Python 3.9 or newer." if sys.version_info < (3, 9) else ""),
    ]
    for tool in ("ffmpeg", "ffprobe"):
        executable = shutil.which(tool)
        if not executable:
            checks.append(Check(tool, "error", "Not found on PATH",
                                "Install your distribution's ffmpeg package, then retry."))
            continue
        try:
            result = _run([executable, "-hide_banner", "-encoders"] if tool == "ffmpeg"
                          else [executable, "-version"])
            if result.returncode:
                checks.append(Check(tool, "error", "Installed but failed to run",
                                    "Check your distribution's ffmpeg installation."))
            elif tool == "ffmpeg" and not any(
                    len(line.split()) > 1 and line.split()[1] == "libx264"
                    for line in result.stdout.splitlines()):
                checks.append(Check(tool, "error", "Required libx264 encoder is unavailable",
                                    "Install an ffmpeg build that includes libx264."))
            else:
                checks.append(Check(tool, "ok", "libx264 available" if tool == "ffmpeg"
                                    else "Available"))
        except (OSError, subprocess.TimeoutExpired) as exc:
            checks.append(Check(tool, "error", f"Could not run ({type(exc).__name__})",
                                "Check your distribution's ffmpeg installation."))
    return checks


def device_checks():
    """Enumerate serial metadata and permissions without opening any port."""
    try:
        from serial.tools.list_ports import comports
        known_ids = {(0x1A86, 0xCA21), (0x1D6B, 0x0121), (0x1D6B, 0x0106), (0x0525, 0xA4A7)}
        ports = [port for port in comports() if (port.vid, port.pid) in known_ids
                 or port.serial_number in ("CT21INCH", "USB7INCH", "20080411")]
        if not ports:
            return [Check("panel", "warning", "No known panel found",
                          "Connect a supported panel. No device is needed for previews or tests.")]
        checks = []
        for port in ports:
            accessible = os.access(port.device, os.R_OK | os.W_OK)
            checks.append(Check("panel", "ok" if accessible else "error",
                                f"{port.device}: " + ("serial access available" if accessible
                                                       else "serial access denied"),
                                installation_context().device_remedy() if not accessible else ""))
        return checks
    except Exception as exc:
        return [Check("panel", "warning", f"Could not enumerate ports ({type(exc).__name__})",
                      "Check pyserial and USB device access.")]


def service_check():
    # A manually started owner is valid too. Health checks bypass the panel
    # queue and never start a service or touch the serial connection.
    try:
        from lumi import DeviceError
        from lumi.service import ServiceClient
        try:
            ServiceClient(timeout=.5).request("ping")
            return Check("daemon", "ok", "Panel control API is available")
        except (FileNotFoundError, ConnectionRefusedError):
            pass
        except (OSError, DeviceError) as exc:
            return Check("daemon", "warning", f"Control API unavailable ({type(exc).__name__})",
                         "Check the service log and restart it after upgrading.")
    except ImportError:
        pass
    executable = shutil.which("systemctl")
    if not executable:
        return Check("daemon", "warning", "systemctl is unavailable",
                     "Run lumi daemon manually to keep overlays active after closing the GUI.")
    try:
        result = _run([executable, "--user", "is-active", "lumi.service"])
        if result.returncode == 0 and result.stdout.strip() == "active":
            return Check("daemon", "warning", "User service is active but its control API is unavailable",
                         "After upgrading, run: systemctl --user restart lumi.service")
        return Check("daemon", "warning", "User service is inactive or unavailable",
                     "If installed, start it with: systemctl --user enable --now lumi.service")
    except (OSError, subprocess.TimeoutExpired):
        return Check("daemon", "warning", "Could not query user service",
                     "Check: systemctl --user status lumi.service")


def collect_checks(desktop=False, system_only=False, include_devices=True):
    checks = system_checks()
    if system_only:
        return checks
    for name, label, required in (("serial", "pyserial", True), ("PIL.Image", "Pillow", True),
                                  ("numpy", "NumPy", True),
                                  ("PySide6.QtWidgets", "GUI", desktop),
                                  ("psutil", "sensors", desktop)):
        checks.append(_module(name, label, required))
    if include_devices:
        checks.extend(device_checks())
    checks.append(service_check())
    return checks


def report(checks, json_output=False):
    ok = not any(check.status == "error" for check in checks)
    if json_output:
        print(json.dumps({"schema_version": 1, "ok": ok,
                          "checks": [asdict(check) for check in checks]}, indent=2))
    else:
        print("Lumi diagnostics (read-only)")
        for check in checks:
            print(f"[{check.status.upper()}] {check.name}: {check.message}")
            if check.remedy:
                print(f"  {check.remedy}")
        print("No blocking issues found." if ok else "Resolve the errors above, then retry.")
    return 0 if ok else 1


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--json", action="store_true", help="Print a shareable JSON report")
    parser.add_argument("--desktop", action="store_true", help="Require GUI and sensor dependencies")
    parser.add_argument("--system-only", action="store_true", help="Check system prerequisites before installation")
    parser.add_argument("--no-device", action="store_true", help="Skip serial device enumeration")
    args = parser.parse_args(argv)
    return report(collect_checks(args.desktop, args.system_only, not args.no_device), args.json)


if __name__ == "__main__":
    sys.exit(main())
