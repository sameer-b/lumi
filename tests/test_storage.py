import json
import multiprocessing
from pathlib import Path
from unittest.mock import Mock, patch

import pytest

from lumi import overlay, state, storage


@pytest.fixture
def settings(tmp_path, monkeypatch):
    monkeypatch.setattr(overlay, "STATE_DIR", tmp_path)
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    monkeypatch.setattr(state, "STATE_DIR", tmp_path)
    for name, filename in (("STATE_FILE", "state.json"), ("BRIGHTNESS_FILE", "brightness"), ("UPLOADS_FILE", "uploads.json")):
        monkeypatch.setattr(state, name, tmp_path / filename)
    return tmp_path


def test_legacy_settings_read_without_rewriting_and_migrate_on_save(settings):
    legacy = {"preset": "sysstats", "enabled": False, "extension": {"accent": "blue"}}
    original = json.dumps(legacy)
    overlay.CONFIG_FILE.write_text(original)
    loaded = overlay.load_config()
    assert loaded["schema_version"] == 1
    assert loaded["layout"] == loaded["preset"] == "sysstats"
    assert overlay.CONFIG_FILE.read_text() == original
    overlay.set_enabled(True)
    saved = json.loads(overlay.CONFIG_FILE.read_text())
    assert saved["schema_version"] == 1
    assert saved["extension"] == legacy["extension"]
    assert Path(str(overlay.CONFIG_FILE) + ".bak").read_text() == original


def test_atomic_saves_preserve_symlinks_to_dotfile_settings(settings):
    target = settings / "dotfiles" / "overlay.json"
    target.parent.mkdir()
    target.write_text('{"layout":"clock"}')
    overlay.CONFIG_FILE.symlink_to(target)
    overlay.set_enabled(False)
    assert overlay.CONFIG_FILE.is_symlink()
    assert json.loads(target.read_text())["enabled"] is False
    assert target.with_name("overlay.json.bak").exists()


def test_unknown_layout_and_extension_fields_survive_readout_updates(settings):
    overlay.save_config({"layout": "temporarily-missing-custom-face", "extension": {"name": "custom"},
                         "stats": {"cpu.freq": {"extension": {"spacing": 4}}, "custom.sensor": {"color": "red"}}})
    overlay.set_stat_settings({"cpu.freq": {"unit": "GHz"}})
    cfg = overlay.load_config()
    assert cfg["layout"] == "temporarily-missing-custom-face"
    assert cfg["extension"] == {"name": "custom"}
    assert cfg["stats"]["custom.sensor"] == {"color": "red"}
    assert cfg["stats"]["cpu.freq"]["extension"] == {"spacing": 4}
    assert cfg["stats"]["cpu.freq"]["unit"] == "GHz"


def test_playback_migrates_legacy_data_and_preserves_extra_fields(settings):
    original = {"kind": "video", "path": "/media/clip.mp4", "device_name": "/video/clip.mp4", "extension": 7}
    state.STATE_FILE.write_text(json.dumps(original))
    loaded = state.load_last()
    assert loaded == {**original, "schema_version": 1, "rotate": 0}
    assert "schema_version" not in json.loads(state.STATE_FILE.read_text())
    state.save_last("image", "/media/face.png", rotate=90)
    assert json.loads(state.STATE_FILE.read_text())["schema_version"] == 1


def test_brightness_and_upload_history_remain_readable_by_old_versions(settings):
    state.save_brightness(40)
    state.log_upload("/video/a.mp4")
    state.log_upload("/video/a.mp4")
    assert int(state.BRIGHTNESS_FILE.read_text()) == 40
    assert json.loads(state.UPLOADS_FILE.read_text()) == ["/video/a.mp4"]


def test_failed_primary_replace_preserves_previous_state_and_cleans_temporary_files(settings):
    state.save_brightness(30)
    before = state.BRIGHTNESS_FILE.read_bytes()
    replace = storage.os.replace

    def fail_primary(source, destination):
        if destination == state.BRIGHTNESS_FILE:
            raise OSError("simulated replace failure")
        return replace(source, destination)

    with patch.object(storage.os, "replace", side_effect=fail_primary):
        with pytest.raises(storage.PersistenceError, match="replace failure"):
            state.save_brightness(60)
    assert state.BRIGHTNESS_FILE.read_bytes() == before
    assert state.load_brightness() == 30
    assert list(settings.glob("*.tmp")) == []


def test_failed_flush_does_not_truncate_live_settings(settings):
    state.save_brightness(25)
    with patch.object(storage.os, "fsync", side_effect=OSError("simulated disk error")):
        with pytest.raises(storage.PersistenceError, match="disk error"):
            state.save_brightness(90)
    assert state.load_brightness() == 25
    assert list(settings.glob("*.tmp")) == []


def test_corrupt_read_uses_backup_without_replacing_original(settings):
    overlay.save_config({"layout": "sensors", "enabled": False})
    overlay.set_enabled(True)
    broken = b'{"enabled": tru'
    overlay.CONFIG_FILE.write_bytes(broken)
    recovered = overlay.load_config()
    assert recovered["layout"] == "sensors"
    assert recovered["enabled"] is False
    assert overlay.CONFIG_FILE.read_bytes() == broken
    overlay.set_enabled(True)
    assert Path(str(overlay.CONFIG_FILE) + ".corrupt").read_bytes() == broken
    assert overlay.load_config()["enabled"] is True


@pytest.mark.parametrize("broken", [b"{", b"[]", b"null", b"\xff\xfe", b'{"extension":NaN}'])
def test_invalid_overlay_without_backup_uses_defaults_but_preserves_data(settings, broken):
    overlay.CONFIG_FILE.write_bytes(broken)
    assert overlay.load_config()["layout"] == "clock"
    assert overlay.CONFIG_FILE.read_bytes() == broken


@pytest.mark.parametrize("field,value", [("kind", "other"), ("path", []), ("rotate", 45), ("device_name", {})])
def test_invalid_playback_never_reaches_resume_code(settings, field, value):
    raw = {"kind": "video", "path": "/clip.mp4", "rotate": 0, "device_name": None, field: value}
    state.STATE_FILE.write_text(json.dumps(raw))
    assert state.load_last() is None
    assert json.loads(state.STATE_FILE.read_text()) == raw


@pytest.mark.parametrize("filename,save,load", [
    ("overlay.json", lambda: overlay.save_config({}), overlay.load_config),
    ("state.json", lambda: state.save_last("video", "/clip.mp4"), state.load_last),
    ("uploads.json", lambda: state.log_upload("a.mp4"), state.load_uploads),
    ("brightness", lambda: state.save_brightness(50), state.load_brightness),
])
def test_newer_schemas_are_never_overwritten(settings, filename, save, load):
    path = settings / filename
    original = b'{"schema_version":2,"future":"keep me"}'
    path.write_bytes(original)
    with pytest.raises(storage.UnsupportedSchema, match="newer Lumi"):
        load()
    with pytest.raises(storage.UnsupportedSchema):
        save()
    assert path.read_bytes() == original


def test_newer_backup_is_preserved_even_when_primary_is_supported(settings):
    state.save_brightness(40)
    backup = Path(str(state.BRIGHTNESS_FILE) + ".bak")
    future = b'{"schema_version":9,"future":true}'
    backup.write_bytes(future)
    with pytest.raises(storage.UnsupportedSchema):
        state.save_brightness(60)
    assert state.load_brightness() == 40
    assert backup.read_bytes() == future


@pytest.mark.parametrize("filename", ["overlay.json", "state.json"])
def test_newer_settings_are_rejected_before_opening_hardware(settings, filename):
    from lumi.session import PanelSession
    (settings / filename).write_text('{"schema_version":2}')
    with patch("lumi.session.Device") as device:
        with pytest.raises(storage.UnsupportedSchema):
            PanelSession().connect()
    device.assert_not_called()


def test_cleared_playback_and_history_do_not_resurrect_from_backups(settings):
    state.save_last("video", "/clip.mp4")
    state.log_upload("/video/clip.mp4")
    state.clear_last()
    state.clear_uploads()
    assert json.loads(state.STATE_FILE.read_text()) is None
    assert json.loads(state.UPLOADS_FILE.read_text()) == []
    state.STATE_FILE.write_text("broken")
    state.UPLOADS_FILE.write_text("broken")
    assert state.load_last() is None
    assert state.load_uploads() == []


def test_deleted_playback_file_remains_cleared_with_legacy_backup(settings):
    state.save_last("video", "/clip.mp4")
    state.STATE_FILE.unlink()  # Matches clear_last in older releases.
    assert state.load_last() is None


def test_no_change_does_not_rewrite_files(settings):
    overlay.save_config({"layout": "clock"})
    with patch.object(storage, "atomic_bytes") as write:
        overlay.set_layout("clock")
    write.assert_not_called()


def test_repeated_preview_reads_do_not_spam_corruption_warnings(settings, caplog):
    overlay.CONFIG_FILE.write_text("broken")
    for _ in range(5):
        overlay.load_config()
    warnings = [record for record in caplog.records if "without overwriting" in record.message]
    assert len(warnings) == 1


def test_disk_errors_do_not_trigger_usb_recovery(settings):
    import errno
    from lumi.service import ControlServer, Request
    from lumi.session import PanelSession
    owner = PanelSession()
    owner.dev = Mock(width=480, height=480)
    owner.connection_state = "ready"
    dev = owner.dev
    with patch.object(storage.os, "fsync", side_effect=OSError(errno.EIO, "disk error")):
        request = Request("brightness", {"level": 40})
        ControlServer(owner)._execute(request)
    assert request.events.get_nowait()["ok"] is False
    assert owner.dev is dev
    dev.close.assert_not_called()


@pytest.mark.parametrize("mode", ["image", "video"])
def test_upload_history_failures_are_reported_without_claiming_upload_failed(settings, monkeypatch, caplog, mode):
    from types import SimpleNamespace
    from PIL import Image
    from lumi import media
    monkeypatch.setattr(media, "LOCAL_MEDIA_DIR", str(settings / "cache"))
    source = settings / ("source.png" if mode == "image" else "source.mp4")
    if mode == "image":
        Image.new("RGB", (8, 8)).save(source)
    else:
        source.write_bytes(b"prepared video")
    replies = ["media_stop", "create_success", "file_rev_done",
               "play_img_ok" if mode == "image" else "play_video_success"]
    with patch.object(media, "send_cmd"), patch.object(media, "bulk_write"), \
            patch.object(media, "read_text", side_effect=replies), \
            patch.object(state, "log_upload", side_effect=storage.PersistenceError("disk full")):
        upload = media.upload_image if mode == "image" else media.upload_video
        result = upload(SimpleNamespace(lcd=Mock()), source)
    assert result.startswith("/mnt/SDCARD/")
    assert "local upload history could not be saved" in caplog.text


def _add_uploads(path, prefix):
    from lumi import state
    state.UPLOADS_FILE = Path(path)
    for index in range(8):
        state.log_upload(f"{prefix}-{index}.mp4")


def test_upload_updates_are_not_lost_across_processes(settings):
    context = multiprocessing.get_context("spawn")
    workers = [context.Process(target=_add_uploads, args=(str(state.UPLOADS_FILE), f"worker-{index}"))
               for index in range(4)]
    try:
        for worker in workers:
            worker.start()
        for worker in workers:
            worker.join(15)
            assert worker.exitcode == 0
        assert len(state.load_uploads()) == 32
    finally:
        for worker in workers:
            if worker.is_alive():
                worker.terminate()
                worker.join(2)
