import json

from lumi import defaults, faces, overlay, state


def test_fresh_setup_uses_portable_performance_face_and_brightness(tmp_path, monkeypatch):
    monkeypatch.setattr(overlay, 'CONFIG_FILE', tmp_path / 'overlay.json')
    monkeypatch.setattr(state, 'BRIGHTNESS_FILE', tmp_path / 'brightness')
    cfg = overlay.load_config()
    assert cfg['face']['id'] == defaults.FACE_ID
    assert faces.DEFAULT_FACE_ID == defaults.FACE_ID
    assert cfg['face']['options']['font_family'] == 'asset:lumi-oxanium'
    assert cfg['face']['options']['frequency_unit'] == 'GHz'
    assert cfg['face']['options']['time_format'] == '12h'
    assert state.load_brightness() == 100
    faces.check_budget(cfg['face']['definition'], cfg['face']['options'])
    assert set(overlay.get_layout(cfg).keys) == {'clock.time', 'cpu.freq', 'cpu.temp', 'gpu.temp', 'cpu.load', 'mem.load'}
    text = json.dumps(cfg)
    assert '/home/' not in text and '/mnt/' not in text and 'user:' not in text


def test_defaults_preserve_existing_legacy_and_custom_config(tmp_path, monkeypatch):
    monkeypatch.setattr(overlay, 'CONFIG_FILE', tmp_path / 'overlay.json')
    monkeypatch.setattr(state, 'BRIGHTNESS_FILE', tmp_path / 'brightness')
    overlay.save_config({'enabled': False, 'layout': 'clock', 'custom': 7})
    state.save_brightness(0)
    before = overlay.CONFIG_FILE.read_bytes()
    assert overlay.load_config()['custom'] == 7
    assert overlay.load_config()['enabled'] is False
    assert state.load_brightness() == 0
    assert overlay.CONFIG_FILE.read_bytes() == before


def test_corrupt_existing_config_keeps_legacy_recovery_default(tmp_path, monkeypatch):
    monkeypatch.setattr(overlay, 'CONFIG_FILE', tmp_path / 'overlay.json')
    overlay.CONFIG_FILE.write_text('{broken')
    cfg = overlay.load_config()
    assert cfg['layout'] == 'clock'
    assert overlay.CONFIG_FILE.read_text() == '{broken'
