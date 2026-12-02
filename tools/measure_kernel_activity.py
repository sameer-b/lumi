"""Bounded Linux perf tracepoint counts and optional CPU-package energy readings.

Needs permission for perf/tracefs and RAPL. Does not change global tracing,
load modules, touch a panel, or infer wall power from CPU-package energy.
"""
import argparse
import ctypes
from datetime import datetime, timezone
import fcntl
import json
import math
import os
from pathlib import Path
import platform
import re
import struct
import time


class Attr(ctypes.Structure):
    _fields_ = [('type', ctypes.c_uint32), ('size', ctypes.c_uint32),
                ('config', ctypes.c_uint64), ('sample_period', ctypes.c_uint64),
                ('sample_type', ctypes.c_uint64), ('read_format', ctypes.c_uint64),
                ('flags', ctypes.c_uint64), ('wakeup_events', ctypes.c_uint32),
                ('bp_type', ctypes.c_uint32), ('config1', ctypes.c_uint64)]


def cpu_ids(text):
    ids = set()
    for item in text.strip().split(','):
        pieces = item.split('-')
        if len(pieces) not in (1, 2) or not all(p.isdecimal() for p in pieces):
            raise ValueError('Invalid CPU set.')
        start, end = int(pieces[0]), int(pieces[-1])
        if not 0 <= start <= end < 4096:
            raise ValueError('Invalid CPU range.')
        ids.update(range(start, end + 1))
    if not 1 <= len(ids) <= 256:
        raise ValueError('Capture supports one to 256 online CPUs.')
    return sorted(ids)


def counter_value(data):
    if len(data) != 24:
        raise ValueError('Incomplete perf counter record.')
    count, enabled, running = struct.unpack('=QQQ', data)
    if not 0 < running <= enabled:
        raise ValueError('Counter did not run for a valid interval.')
    return dict(count=count, enabled_ns=enabled, running_ns=running,
                running_fraction=running / enabled)


def energy_delta(start, end, maximum):
    if not 0 <= start < maximum or not 0 <= end < maximum:
        raise ValueError('Invalid RAPL reading/range.')
    return ((end - start) % maximum) / 1_000_000


def identity(pid):
    return Path(f'/proc/{pid}/stat').read_text().rsplit(')', 1)[1].split()[19]


def tids(pid):
    return sorted(int(p.name) for p in Path(f'/proc/{pid}/task').iterdir())


def open_counter(event_id, cpu, expression):
    if platform.machine() != 'x86_64' or ctypes.sizeof(Attr) != 64:
        raise ValueError('This perf ABI implementation is qualified only on x86_64.')
    attr = Attr(type=2, size=64, config=event_id, read_format=3, flags=1)
    libc = ctypes.CDLL(None, use_errno=True)
    libc.syscall.restype = ctypes.c_long
    fd = libc.syscall(298, ctypes.byref(attr), -1, cpu, -1, 8)
    if fd < 0:
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error))
    try:
        fcntl.ioctl(fd, 0x40082406, expression.encode() + b'\0')
    except BaseException:
        os.close(fd)
        raise
    return fd


def capture(pid, duration):
    if type(pid) is not int or pid <= 0:
        raise ValueError('A positive owner PID is required.')
    if not math.isfinite(duration) or not 1 <= duration <= 600:
        raise ValueError('Duration must be between one and 600 seconds.')
    owner_start = identity(pid)
    captured_tids = tids(pid)
    if len(captured_tids) > 128:
        raise ValueError('Too many owner tasks for a bounded event filter.')
    cpus = cpu_ids(Path('/sys/devices/system/cpu/online').read_text())
    tracing = Path('/sys/kernel/tracing/events')
    events = [('owner_task_wakeups', 'sched/sched_wakeup',
               ' || '.join(f'pid == {tid}' for tid in captured_tids)),
              ('system_cpu_idle_exits', 'power/cpu_idle', 'state == 4294967295')]
    counters = []
    domains = []
    for path in Path('/sys/class/powercap').glob('intel-rapl:*'):
        if re.fullmatch(r'intel-rapl:[0-9]+', path.name) and (path / 'name').read_text().strip().startswith('package-'):
            domains.append(dict(path=path, name=(path / 'name').read_text().strip(),
                                maximum=int((path / 'max_energy_range_uj').read_text())))
    try:
        for label, event, expression in events:
            event_id = int((tracing / event / 'id').read_text())
            for cpu in cpus:
                counters.append((label, cpu, open_counter(event_id, cpu, expression)))
        energy_start = [int((d['path'] / 'energy_uj').read_text()) for d in domains]
        started = time.monotonic()
        for _, _, fd in counters:
            fcntl.ioctl(fd, 0x2400, 0)
        time.sleep(duration)
        for _, _, fd in counters:
            fcntl.ioctl(fd, 0x2401, 0)
        elapsed = time.monotonic() - started
        energy_end = [int((d['path'] / 'energy_uj').read_text()) for d in domains]
        counts = {}
        for label, cpu, fd in counters:
            counts.setdefault(label, []).append(dict(cpu=cpu, **counter_value(os.read(fd, 24))))
        packages = []
        for domain, start, end in zip(domains, energy_start, energy_end):
            joules = energy_delta(start, end, domain['maximum'])
            packages.append(dict(name=domain['name'], joules=joules,
                                 mean_package_w=joules / elapsed, start_uj=start, end_uj=end,
                                 range_uj=domain['maximum'], wrapped_once=end < start))
        after_tids = tids(pid)
        return dict(completed=True, owner_pid=pid, captured_tids=captured_tids,
                    end_tids=after_tids, new_end_tids=sorted(set(after_tids) - set(captured_tids)),
                    owner_identity_unchanged=identity(pid) == owner_start,
                    online_cpus_unchanged=cpus == cpu_ids(Path('/sys/devices/system/cpu/online').read_text()),
                    elapsed_s=elapsed, counters=counts,
                    totals={label:sum(row['count'] for row in rows) for label, rows in counts.items()},
                    minimum_running_fraction=min(row['running_fraction'] for rows in counts.values() for row in rows),
                    cpu_package_energy=packages,
                    scope='Wakeups target only tasks present at capture start; transient/new tasks and subprocesses are excluded. CPU idle exits and package energy include all host workloads. RAPL deltas assume at most one wrap. No wall-power or controlled-idle claim.')
    finally:
        for _, _, fd in counters:
            os.close(fd)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--pid', type=int, required=True)
    parser.add_argument('--duration', type=float, default=120)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    descriptor = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_CLOEXEC, 0o600)
    with os.fdopen(descriptor, 'w') as output:
        result = dict(started_utc=datetime.now(timezone.utc).isoformat(), kernel=platform.release())
        try:
            result.update(capture(args.pid, args.duration))
        except Exception as exc:
            result.update(completed=False, error=f'{type(exc).__name__}: {exc}')
            raise
        finally:
            json.dump(result, output, indent=2); output.write('\n')


if __name__ == '__main__':
    main()
