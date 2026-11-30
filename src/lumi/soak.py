"""Finite read-only owner sampling; never starts the service or sends USB work."""
from datetime import datetime, timezone
import json
import math
import os
import platform
import time

from lumi import DeviceError, __version__
from lumi.service import ServiceClient

MAX_OUTPUT = 64 * 1024 * 1024


def capture(path, duration=28800, interval=60, label=''):
    if type(duration) not in (int, float) or not math.isfinite(duration) or not 1 <= duration <= 86400:
        raise ValueError('Soak duration must be between one second and 24 hours.')
    if type(interval) not in (int, float) or not math.isfinite(interval) or not 10 <= interval <= 3600:
        raise ValueError('Soak sample spacing must be between 10 seconds and one hour.')
    if not isinstance(label, str) or len(label) > 300 or (label and not label.isprintable()):
        raise ValueError('Soak label must be at most 300 printable characters.')
    # Exclusive creation protects prior evidence; private permissions protect
    # any device error strings that may include local paths.
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_CLOEXEC, 0o600)
    used, samples, errors = 0, 0, 0
    started = time.monotonic()
    with os.fdopen(descriptor, 'w') as output:
        def write(record):
            nonlocal used
            data = json.dumps(record, allow_nan=False) + '\n'
            size = len(data.encode())
            if size > 128 * 1024 or used + size > MAX_OUTPUT:
                raise ValueError('Soak evidence reached its bounded output limit.')
            output.write(data); output.flush(); used += size

        write(dict(type='header', schema_version=1, version=__version__, python=platform.python_version(),
            platform=platform.platform(), label=label, duration_s=duration, interval_s=interval,
            started_utc=datetime.now(timezone.utc).isoformat(), hardware_validation='Not established by this recorder'))
        while True:
            elapsed = time.monotonic() - started
            try:
                result = ServiceClient(timeout=5).request('performance')
                write(dict(type='sample', elapsed_s=elapsed, report=result)); samples += 1
            except (DeviceError, OSError) as exc:
                write(dict(type='error', elapsed_s=elapsed, error=str(exc)[:1000])); errors += 1
                # A timed-out accepted read might still be queued. Stop rather
                # than accumulating more requests behind a long transfer.
                write(dict(type='summary', samples=samples, errors=errors, completed=False,
                           elapsed_s=time.monotonic() - started))
                return dict(samples=samples, errors=errors, completed=False)
            now = time.monotonic() - started
            if now >= duration:
                break
            next_sample = min(duration, (math.floor(now / interval) + 1) * interval)
            time.sleep(max(0, next_sample - now))
        write(dict(type='summary', samples=samples, errors=errors, completed=True, elapsed_s=time.monotonic() - started))
    return dict(samples=samples, errors=errors, completed=True)
