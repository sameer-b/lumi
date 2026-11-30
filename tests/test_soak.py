import json
from unittest.mock import Mock

import pytest

from lumi import cli, soak


def test_soak_is_finite_read_only_private_and_includes_final_sample(tmp_path, monkeypatch):
    now = [0.]
    monkeypatch.setattr(soak.time, 'monotonic', lambda: now[0])
    monkeypatch.setattr(soak.time, 'sleep', lambda seconds: now.__setitem__(0, now[0] + seconds))
    client = Mock(); client.return_value.request.return_value = {'process': {'pid': 123}, 'counters': {}}
    monkeypatch.setattr(soak, 'ServiceClient', client)
    path = tmp_path / 'soak.jsonl'
    assert soak.capture(path, 20, 10, 'Test firmware') == dict(samples=3, errors=0, completed=True)
    records = [json.loads(line) for line in path.read_text().splitlines()]
    assert [r['elapsed_s'] for r in records if r['type'] == 'sample'] == [0, 10, 20]
    assert records[-1]['completed'] and path.stat().st_mode & 0o777 == 0o600
    assert all(call.args == ('performance',) for call in client.return_value.request.call_args_list)
    assert client.call_args.kwargs['timeout'] == 5
    with pytest.raises(FileExistsError):
        soak.capture(path, 1)


def test_failed_report_stops_without_backlogging_or_overwriting_evidence(tmp_path, monkeypatch):
    client = Mock(); client.return_value.request.side_effect = soak.DeviceError('request timed out')
    monkeypatch.setattr(soak, 'ServiceClient', client)
    path = tmp_path / 'failed.jsonl'
    result = soak.capture(path, 20, 10)
    assert result == dict(samples=0, errors=1, completed=False)
    client.return_value.request.assert_called_once_with('performance')
    assert 'request timed out' in path.read_text()
    assert cli.main(['soak', '--output', str(path)]) == 2


@pytest.mark.parametrize('duration,interval', [(0, 10), (86401, 10), (1, 1), (1, float('inf')), (float('nan'), 10)])
def test_invalid_soak_options_do_not_create_files(tmp_path, duration, interval):
    path = tmp_path / 'invalid'
    with pytest.raises(ValueError):
        soak.capture(path, duration, interval)
    assert not path.exists()
