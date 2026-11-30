from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch
import json
import shutil
import subprocess
import threading
import os

import pytest

from lumi import conversion_cache as cache, media, overlay, state
from lumi.session import PanelSession


@pytest.fixture(autouse=True)
def isolated_cache(tmp_path, monkeypatch):
    monkeypatch.setattr(cache, "CACHE_DIR", tmp_path / "conversions")
    monkeypatch.setattr(media, "LOCAL_MEDIA_DIR", str(tmp_path / "saved-media"))
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    monkeypatch.setattr(overlay, "STATE_DIR", tmp_path)
    for name in ("STATE_FILE", "BRIGHTNESS_FILE", "UPLOADS_FILE"):
        monkeypatch.setattr(state, name, tmp_path / name)
    monkeypatch.setattr(state, "STATE_DIR", tmp_path)
    overlay.save_config({"enabled": False})


def _source(tmp_path, name="clip.gif", content=b"source"):
    path = tmp_path / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(content)
    return path


def _build(source, output):
    output.write_bytes(b"encoded")


def test_content_and_recipe_keys_prevent_basename_mtime_collisions(tmp_path):
    first = _source(tmp_path / "first")
    second = _source(tmp_path / "second", content=b"different")
    os.utime(first, (1000, 1000))
    os.utime(second, (1000, 1000))
    builder = Mock(side_effect=_build)
    with cache.prepared(first, {"rotate": 0}, ".mp4", builder) as original:
        first_key = original.name
    with cache.prepared(first, {"rotate": 0}, ".mp4", builder) as again:
        assert again.name == first_key
    identical = _source(tmp_path, "copy.gif")
    with cache.prepared(identical, {"rotate": 0}, ".mp4", builder) as reused:
        assert reused.name == first_key
    with cache.prepared(second, {"rotate": 0}, ".mp4", builder) as other:
        assert other.name != first_key
    with cache.prepared(first, {"rotate": 90}, ".mp4", builder) as rotated:
        assert rotated.name != first_key
    first.write_bytes(b"changed")
    with cache.prepared(first, {"rotate": 0}, ".mp4", builder) as changed:
        assert changed.name != first_key
    assert builder.call_count == 4


def test_corrupt_output_is_rebuilt_even_when_size_matches(tmp_path):
    source = _source(tmp_path)
    builder = Mock(side_effect=_build)
    with cache.prepared(source, {}, ".mp4", builder) as output:
        output.write_bytes(b"corrupt")
    with cache.prepared(source, {}, ".mp4", builder) as output:
        assert output.read_bytes() == b"encoded"
    assert builder.call_count == 2


def test_failed_or_changed_source_never_publishes_partial_conversion(tmp_path):
    source = _source(tmp_path)
    def failed(source, output):
        output.write_bytes(b"partial")
        raise ValueError("encoder failed")
    with pytest.raises(ValueError, match="encoder failed"):
        with cache.prepared(source, {}, ".mp4", failed):
            pass
    assert cache.info()["entries"] == 0
    assert not list(cache.CACHE_DIR.glob(".lumi-convert-*"))
    def changed(source, output):
        output.write_bytes(b"encoded")
        source.write_bytes(b"new content")
    with pytest.raises(ValueError, match="Source changed"):
        with cache.prepared(source, {}, ".mp4", changed):
            pass
    assert cache.info()["entries"] == 0


def test_disk_lru_enforces_bytes_and_entries_without_touching_saved_media(tmp_path, monkeypatch):
    monkeypatch.setattr(cache, "MAX_BYTES", 15)
    monkeypatch.setattr(cache, "MAX_ENTRIES", 2)
    saved = Path(media.LOCAL_MEDIA_DIR) / "keep.mp4"
    saved.parent.mkdir()
    saved.write_bytes(b"user library copy")
    outputs = []
    for index in range(4):
        source = _source(tmp_path, f"clip{index}.gif", str(index).encode())
        with cache.prepared(source, {}, ".mp4", _build) as output:
            outputs.append(output)
    assert cache.info()["entries"] == 2
    assert cache.info()["bytes"] == 14
    assert not outputs[0].exists()
    cache.clear()
    assert cache.info()["entries"] == 0
    assert saved.read_bytes() == b"user library copy"


def test_active_consumer_lease_blocks_eviction(tmp_path):
    source = _source(tmp_path)
    started, finished = threading.Event(), threading.Event()
    def clear():
        started.set()
        cache.clear()
        finished.set()
    with cache.prepared(source, {}, ".mp4", _build) as output:
        worker = threading.Thread(target=clear)
        worker.start()
        assert started.wait(1)
        assert not finished.wait(.05)
        assert output.exists()
    worker.join(2)
    assert finished.is_set()
    assert not output.exists()


def test_clear_removes_abandoned_owned_files_and_preserves_unrelated_files(tmp_path):
    cache.CACHE_DIR.mkdir()
    abandoned = cache.CACHE_DIR / ".lumi-convert-abandoned.mp4"
    abandoned.write_bytes(b"partial")
    orphan = cache.CACHE_DIR / ("a" * 64 + ".json")
    orphan.write_text("{}")
    unrelated = cache.CACHE_DIR / "notes.txt"
    unrelated.write_text("keep")
    cache.clear()
    assert not abandoned.exists()
    assert not orphan.exists()
    assert unrelated.read_text() == "keep"


def test_metadata_failure_still_enforces_payload_budget(tmp_path, monkeypatch):
    monkeypatch.setattr(cache, "MAX_BYTES", 10)
    first = _source(tmp_path)
    with cache.prepared(first, {}, ".mp4", _build):
        pass
    second = _source(tmp_path, "other.gif", b"other")
    with patch.object(cache, "atomic_bytes", side_effect=OSError("disk full")):
        with pytest.raises(OSError):
            with cache.prepared(second, {}, ".mp4", _build):
                pass
    assert cache.info()["bytes"] <= 10


def test_positioned_image_cache_tracks_geometry(tmp_path):
    source = _source(tmp_path, "photo.png")
    geom = {"src_w": 8, "src_h": 8, "scale": 1, "offset": [0, 0]}
    def render(source, geometry, output, **kwargs):
        output.write_bytes(b"prepared image")
    with patch.object(media, "render_image_positioned", side_effect=render) as render:
        for _ in range(2):
            with media.prepared_positioned(source, geom) as (_, mode):
                assert mode == "image"
        with media.prepared_positioned(source, {**geom, "offset": [1, 0]}):
            pass
    assert render.call_count == 2


def _owner():
    owner = PanelSession()
    owner.dev = Mock(width=480, height=480)
    owner.dev.upload_video.return_value = "/mnt/SDCARD/video/stored.mp4"
    owner.connection_state = "ready"
    return owner


def test_upload_reuse_and_overwrite_delete_invalidation(tmp_path):
    source = _source(tmp_path, "ready.mp4")
    owner = _owner()
    assert not owner.upload(str(source), play=False)["reused"]
    with patch.object(media, "play_stored", return_value=True):
        assert owner.upload(str(source))["reused"]
    assert owner.dev.upload_video.call_count == 1
    source.write_bytes(b"changed")
    owner.upload(str(source), play=False)
    assert len(owner._uploads) == 1  # Same destination replaced its old content.
    with patch.object(media, "delete_file"), patch.object(media, "stop_media"):
        owner.delete(["stored.mp4"])
    assert not owner._uploads


def test_cached_no_play_preserves_playback_and_disconnect_clears_reuse(tmp_path):
    source = _source(tmp_path, "ready.mp4")
    owner = _owner()
    owner.upload(str(source), play=False)
    owner.playing = "/mnt/SDCARD/video/other.mp4"
    result = owner.upload(str(source), play=False)
    assert result["reused"]
    assert owner.playing.endswith("other.mp4")
    owner.lost(OSError("disconnect"))
    assert not owner._uploads


def test_upload_cache_has_a_fixed_entry_bound(tmp_path):
    source = _source(tmp_path, "ready.mp4")
    owner = _owner()
    counter = iter(range(129))
    owner.dev.upload_video.side_effect = lambda *args, **kwargs: f"/mnt/SDCARD/video/{next(counter)}.mp4"
    for index in range(129):
        source.write_bytes(str(index).encode())
        owner.upload(str(source), play=False)
    assert len(owner._uploads) == 128


def test_encoder_guard_kills_work_that_exceeds_output_limit(tmp_path, monkeypatch):
    monkeypatch.setattr(cache, "MAX_BYTES", 2)
    output = _source(tmp_path, "partial.mp4", b"large")
    process = Mock()
    process.wait.side_effect = [subprocess.TimeoutExpired("ffmpeg", .2), 0]
    process.__enter__ = Mock(return_value=process)
    process.__exit__ = Mock(return_value=False)
    with patch.object(media.subprocess, "Popen", return_value=process):
        with pytest.raises(ValueError, match="512 MiB"):
            media._run_encoder(["ffmpeg"], output)
    process.kill.assert_called_once()


def test_real_gif_conversion_is_finite_and_reused(tmp_path):
    if not shutil.which("ffmpeg") or not shutil.which("ffprobe"):
        pytest.skip("Requires ffmpeg/ffprobe")
    from PIL import Image
    source = tmp_path / "loop.gif"
    Image.new("RGB", (8, 8), "red").save(source, save_all=True,
        append_images=[Image.new("RGB", (8, 8), "blue")], duration=80, loop=0)
    with patch.object(media, "transcode_video", wraps=media.transcode_video) as transcode:
        with media.prepared_video(source) as output:
            data = json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-show_streams", "-of", "json", str(output)]))
            assert any(stream.get("codec_name") == "h264" and stream["width"] == stream["height"] == 480 for stream in data["streams"])
        with media.prepared_video(source):
            pass
    assert transcode.call_count == 1
