from copy import deepcopy
from datetime import datetime
import json
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

import pytest
from PIL import Image, ImageDraw

from lumi import DeviceError, cli, faces, media, overlay, sensors, state
from lumi.session import PanelSession
from lumi.storage import PersistenceError, UnsupportedSchema
from lumi.widgets import DrawContext


@pytest.fixture
def face_env(tmp_path, monkeypatch):
    monkeypatch.setattr(faces, "USER_DIR", tmp_path / "faces")
    monkeypatch.setattr(overlay, "STATE_DIR", tmp_path)
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    monkeypatch.setattr(state, "STATE_DIR", tmp_path)
    for key in ("STATE_FILE", "BRIGHTNESS_FILE", "UPLOADS_FILE"):
        monkeypatch.setattr(state, key, tmp_path / key)
    monkeypatch.setattr(sensors, "default_sources", lambda: [])
    overlay.save_config({"enabled": False, "layout": "clock"})
    return tmp_path


def definition():
    return faces.get("builtin:telemetry")


def owner():
    session = PanelSession()
    session.dev = Mock(width=480, height=480, size='2.1"')
    session.connection_state = "ready"
    session.playing = "/mnt/SDCARD/video/current.mp4"
    return session


def test_builtin_faces_are_packaged_renderable_and_within_mask_budget():
    catalog, errors = faces.catalog()
    builtins = {key: value for key, value in catalog.items() if key.startswith("builtin:")}
    assert set(builtins) == {"builtin:default-performance", "builtin:minimal-clock", "builtin:telemetry", "builtin:compact-stats",
                             "builtin:glass-glacier", "builtin:glass-midnight", "builtin:glass-orchid",
                             "builtin:rgb-spectrum", "builtin:rgb-pulse", "builtin:rgb-arcade",
                             "builtin:color-sunrise", "builtin:color-lagoon", "builtin:color-confetti",
                             "builtin:maximal-command", "builtin:maximal-festival",
                             "builtin:minimal-paper", "builtin:minimal-focus"}
    assert not [error for error in errors if "builtin" in error]
    for document in builtins.values():
        for unit in ("MHz", "GHz"):
            faces.check_budget(document, {"frequency_unit": unit})
        image = faces.preview(document)
        assert image.size == (184, 184)
        assert image.getpixel((0, 0))[3] == 0
        assert image.getbbox()


@pytest.mark.parametrize("mutate", [
    lambda doc: doc.update(id="../../outside"),
    lambda doc: doc.update(assets={"image": "https://example.invalid/image.png"}),
    lambda doc: doc["layout"]["widgets"][0].update(type="image", path="/etc/passwd"),
    lambda doc: doc["layout"]["widgets"][0].update(data=[]),
    lambda doc: doc["layout"]["widgets"][0].update(format="{value.__class__}"),
    lambda doc: doc["layout"]["widgets"][0].update(format="{value!r}"),
    lambda doc: doc["layout"]["widgets"][0].update(format="{value:{unit}}"),
    lambda doc: doc["layout"]["widgets"][0].update(size=100000),
    lambda doc: doc["layout"]["widgets"][0].update(size=30.5),
    lambda doc: doc["layout"]["widgets"][0].update(pos=[-1, 200]),
    lambda doc: doc["layout"].update(interval=.01),
    lambda doc: doc["layout"].update(widgets=doc["layout"]["widgets"] * 20),
    lambda doc: doc["defaults"].update(accent="url(file:///etc/passwd)"),
    lambda doc: doc.update(panel={"width": 800, "height": 800, "shape": "round"}),
])
def test_invalid_or_executable_face_features_are_rejected(mutate):
    doc = definition()
    mutate(doc)
    with pytest.raises(faces.FaceError):
        faces.validate(doc)


def test_import_export_preserve_options_without_shadowing_builtins(face_env):
    exported = face_env / "download.json"
    faces.export_face("builtin:telemetry", exported, {"accent": "#12AB34", "frequency_unit": "MHz"})
    face_id = faces.import_face(exported)
    assert face_id == "user:telemetry"
    assert faces.get(face_id)["defaults"]["accent"] == "#12AB34"
    assert faces.get(face_id)["defaults"]["frequency_unit"] == "MHz"
    assert faces.get("builtin:telemetry")["defaults"]["accent"] == "#6FD8FF"
    assert faces.import_face(exported) == face_id
    before = (faces.USER_DIR / "telemetry.json").read_bytes()
    changed = json.loads(exported.read_text())
    changed["name"] = "Different face"
    exported.write_text(json.dumps(changed))
    with pytest.raises(faces.FaceError, match="already uses this ID"):
        faces.import_face(exported)
    assert (faces.USER_DIR / "telemetry.json").read_bytes() == before


def test_oversized_and_future_face_files_are_rejected_before_import(face_env):
    path = face_env / "large.json"
    path.write_bytes(b" " * (faces.MAX_BYTES + 1))
    with pytest.raises(faces.FaceError, match="256 KiB"):
        faces.import_face(path)
    doc = definition()
    doc["schema_version"] = faces.SCHEMA_VERSION + 1
    path.write_text(json.dumps(doc))
    with pytest.raises(UnsupportedSchema):
        faces.import_face(path)
    assert not faces.USER_DIR.exists()


def test_fragmented_faces_are_rejected_before_import(face_env):
    doc = definition()
    doc["layout"]["widgets"] = [{"type": "plate", "rect": [index * 14, 0, 7, 480]} for index in range(32)]
    path = face_env / "complex.json"
    path.write_text(json.dumps(doc))
    with pytest.raises(faces.FaceError, match="too complex"):
        faces.import_face(path)
    assert not faces.USER_DIR.exists()


def test_solid_background_is_allowed_because_its_mask_is_contiguous():
    doc = definition()
    doc["layout"]["widgets"] = [{"type": "plate", "rect": [0, 0, 480, 480]}]
    faces.check_budget(doc)


def test_sensor_channels_fall_back_to_portable_roles_and_frequency_units():
    doc = definition()
    layout = faces.compile_layout(doc, {"frequency_unit": "GHz", "sources": {"cpu.freq": "cpu.freq.removed"}})
    widget = layout.widgets[0]
    ctx = DrawContext(480, datetime.now(), faces.sample_metrics())
    assert widget._text_string(ctx)[0] == "CPU 4.2GHz"
    assert "cpu.freq.removed" in layout.keys and "cpu.freq" in layout.keys
    mhz = faces.compile_layout(doc, {"frequency_unit": "MHz"}).widgets[0]
    assert mhz._text_string(ctx)[0] == "CPU 4250MHz"
    doc["layout"]["widgets"][0]["format"] = "CPU {{frequency}} {frequency}"
    escaped = faces.compile_layout(doc).widgets[0]
    assert escaped._text_string(ctx)[0] == "CPU {frequency} 4.2GHz"


def test_applying_face_keeps_media_and_persists_exact_snapshot(face_env):
    session = owner()
    dev = session.dev
    with patch.object(media, "play_stored") as play, patch.object(media, "stop_media") as stop:
        result = session.apply_face("builtin:telemetry", {"accent": "#223344", "frequency_unit": "MHz"})
    assert result["face_id"] == "builtin:telemetry"
    assert session.playing == "/mnt/SDCARD/video/current.mp4"
    assert overlay.load_config()["face"]["options"]["accent"] == "#223344"
    assert overlay.load_config()["face"]["options"]["frequency_unit"] == "MHz"
    assert dev.push_overlay_frame.call_count == 1
    play.assert_not_called()
    stop.assert_not_called()
    dev.close.assert_not_called()
    dev.show_image.assert_not_called()


def test_failed_save_restores_previous_face_without_restarting_media(face_env):
    session = owner()
    session.apply_face("builtin:minimal-clock")
    old_renderer = session.renderer
    save = overlay.save_face_selection

    def fail_new(cfg, face_id):
        if cfg.get("face", {}).get("id") == "builtin:telemetry":
            raise PersistenceError("disk full")
        save(cfg, face_id)

    with patch.object(overlay, "save_face_selection", side_effect=fail_new), patch.object(media, "play_stored") as play:
        with pytest.raises(DeviceError, match="previous overlay restored"):
            session.apply_face("builtin:telemetry")
    assert session.renderer is old_renderer
    assert session.face_id == "builtin:minimal-clock"
    assert overlay.load_config()["face"]["id"] == "builtin:minimal-clock"
    frames = [call.args[0].bgra for call in session.dev.push_overlay_frame.call_args_list]
    assert len(frames) == 3 and frames[0] == frames[2] and frames[0] != frames[1]
    play.assert_not_called()


@pytest.mark.parametrize("fail_save", [False, True])
def test_face_transfer_preserves_concurrent_sensor_edits(face_env, fail_save):
    session = owner()
    session.apply_face("builtin:minimal-clock")
    session.dev.push_overlay_frame.side_effect = lambda frame: overlay.set_stat_settings({"cpu.freq": {"x": 123}})
    save = overlay.save_face_selection

    def commit(cfg, face_id):
        if fail_save and cfg.get("face", {}).get("id") == "builtin:telemetry":
            raise PersistenceError("Disk full")
        save(cfg, face_id)

    with patch.object(overlay, "save_face_selection", side_effect=commit):
        if fail_save:
            with pytest.raises(DeviceError, match="previous overlay restored"):
                session.apply_face("builtin:telemetry")
        else:
            session.apply_face("builtin:telemetry")
    assert overlay.load_config()["stats"]["cpu.freq"]["x"] == 123


def test_failed_first_face_save_clears_candidate_and_keeps_overlay_disabled(face_env):
    session = owner()
    save = overlay.save_face_selection

    def fail_candidate(cfg, face_id):
        if cfg.get("layout") == "face":
            raise PersistenceError("Disk full")
        return save(cfg, face_id)

    with patch.object(overlay, "save_face_selection", side_effect=fail_candidate):
        with pytest.raises(DeviceError, match="previous overlay restored"):
            session.apply_face("builtin:telemetry")
    session.dev.clear_overlay.assert_called_once()
    assert session.renderer is None
    assert session.face_id is None
    assert not overlay.load_config()["enabled"]


def test_partial_serial_failure_never_sends_a_recovery_frame_into_broken_stream(face_env):
    import serial
    session = owner()
    session.apply_face("builtin:minimal-clock")
    session.dev.push_overlay_frame.reset_mock()
    session.dev.push_overlay_frame.side_effect = serial.SerialTimeoutException("USB stalled")
    with pytest.raises(serial.SerialTimeoutException):
        session.apply_face("builtin:telemetry")
    assert session.dev.push_overlay_frame.call_count == 1
    assert overlay.load_config()["face"]["id"] == "builtin:minimal-clock"


def test_face_snapshot_survives_deleted_import_and_service_restart(face_env):
    path = face_env / "shared.json"
    faces.export_face("builtin:telemetry", path)
    face_id = faces.import_face(path)
    first = owner()
    first.apply_face(face_id)
    (faces.USER_DIR / "telemetry.json").unlink()
    assert overlay.get_layout(overlay.load_config()).id == "telemetry"
    restored = PanelSession()
    with patch("lumi.session.Device", return_value=first.dev):
        restored.connect()
    assert restored.face_id == face_id
    assert restored.renderer.layout.id == "telemetry"


def test_offline_selection_is_saved_without_waking_deliberately_powered_off_panel(face_env):
    session = PanelSession()
    session.connection_state = "powered_off"
    with patch("lumi.session.Device") as device:
        result = session.apply_face("builtin:telemetry")
        session.tick()
    assert result["state"] == "powered_off"
    assert overlay.load_config()["face"]["id"] == "builtin:telemetry"
    device.assert_not_called()


def test_incompatible_panel_is_rejected_before_changes(face_env):
    session = owner()
    session.dev.width = 320
    session.dev.height = 480
    original = overlay.CONFIG_FILE.read_bytes()
    with pytest.raises(faces.FaceError, match="480"):
        session.apply_face("builtin:telemetry")
    assert overlay.CONFIG_FILE.read_bytes() == original
    session.dev.push_overlay_frame.assert_not_called()


def test_saved_future_face_schema_is_not_reset_to_a_backup(face_env):
    cfg = overlay.load_config()
    doc = definition()
    doc["schema_version"] = faces.SCHEMA_VERSION + 1
    cfg.update(layout="face", face={"id": "user:telemetry", "definition": doc, "options": {}})
    original = json.dumps(cfg)
    overlay.CONFIG_FILE.write_text(original)
    with pytest.raises(UnsupportedSchema):
        overlay.load_config()
    assert overlay.CONFIG_FILE.read_text() == original


def test_clock_face_does_not_poll_unneeded_sensor_providers(face_env, monkeypatch):
    providers = [cls.__new__(cls) for cls in (sensors.TimeSource, sensors.PsutilSource, sensors.LmSensorsSource, sensors.NvidiaSource)]
    for provider in providers:
        provider.poll = Mock(return_value={})
    providers[0].poll.return_value = {"clock.time": (0, "14:35", 0), "clock.date": (0, "Nov 29", 0)}
    monkeypatch.setattr(sensors, "default_sources", lambda: providers)
    cfg = {"layout": "face", "face": {"definition": faces.get("builtin:minimal-clock"), "options": {}}}
    renderer = overlay.OverlayRenderer(cfg)
    renderer.tick(Mock())
    assert providers[0].poll.call_count == 2
    for provider in providers[1:]:
        provider.poll.assert_not_called()
    assert sensors.PsutilSource in [type(source) for source in sensors.sources_for_keys(["gpu.temp"])]


def test_live_mask_budget_rejection_keeps_previous_frame(face_env):
    session = owner()
    session.apply_face("builtin:telemetry")
    previous = session.renderer._prev.copy()
    session.dev.push_overlay_frame.reset_mock()
    fragmented = Image.new("RGBA", (480, 480))
    draw = ImageDraw.Draw(fragmented)
    for x in range(0, 480, 4):
        draw.rectangle((x, 0, x + 1, 479), fill="white")
    with patch.object(session.renderer.layout, "render", return_value=fragmented):
        assert session.renderer.tick(session.dev) is False
    session.dev.push_overlay_frame.assert_not_called()
    assert (session.renderer._prev == previous).all()


def test_cli_face_commands_use_catalog_or_shared_service(face_env, capsys):
    assert cli.main(["face", "list"]) == 0
    assert "builtin:telemetry" in capsys.readouterr().out
    with patch.object(cli, "_request", return_value={"state": "ready"}) as request:
        assert cli.main(["face", "apply", "builtin:telemetry", "--unit", "MHz"]) == 0
    assert request.call_args.args[1] == "apply_face"
    assert request.call_args.kwargs["options"]["frequency_unit"] == "MHz"
