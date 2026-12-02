import ctypes
import importlib.util
from pathlib import Path
import struct
from types import SimpleNamespace
from unittest.mock import Mock, patch

import pytest


def tool():
    path = Path(__file__).resolve().parents[1] / 'tools/measure_kernel_activity.py'
    spec = importlib.util.spec_from_file_location('kernel_activity', path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_sparse_cpu_sets_are_bounded_and_reject_invalid_ranges():
    measure = tool()
    assert measure.cpu_ids('0-2,5,7-8\n') == [0, 1, 2, 5, 7, 8]
    for value in ['', '3-1', '-1', '0-4096', '0-256', '0,,1']:
        with pytest.raises(ValueError):
            measure.cpu_ids(value)


def test_counter_abi_and_partial_or_invalid_measurements():
    measure = tool()
    assert ctypes.sizeof(measure.Attr) == 64
    assert measure.Attr.flags.offset == 40
    result = measure.counter_value(struct.pack('=QQQ', 100, 200, 150))
    assert result['count'] == 100 and result['running_fraction'] == .75
    for value in [b'', struct.pack('=QQQ', 1, 0, 0), struct.pack('=QQQ', 1, 20, 21)]:
        with pytest.raises(ValueError):
            measure.counter_value(value)


def test_package_energy_wrap_and_invalid_ranges():
    measure = tool()
    assert measure.energy_delta(10, 30, 100) == 20 / 1_000_000
    assert measure.energy_delta(90, 20, 100) == 30 / 1_000_000
    for args in [(100, 20, 100), (-1, 20, 100), (10, 20, 0)]:
        with pytest.raises(ValueError):
            measure.energy_delta(*args)


def test_filter_failure_closes_the_new_perf_descriptor():
    measure = tool()
    libc = SimpleNamespace(syscall=Mock(return_value=91))
    with patch.object(measure.platform, 'machine', return_value='x86_64'), \
         patch.object(measure.ctypes, 'CDLL', return_value=libc), \
         patch.object(measure.fcntl, 'ioctl', side_effect=PermissionError('filter rejected')), \
         patch.object(measure.os, 'close') as close:
        with pytest.raises(PermissionError):
            measure.open_counter(1, 0, 'pid == 123')
    close.assert_called_once_with(91)
