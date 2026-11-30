from concurrent.futures import ThreadPoolExecutor
from copy import deepcopy
from unittest.mock import patch

import pytest

from lumi import cli, faces, overlay
from lumi.cache import ByteCache


@pytest.fixture(autouse=True)
def isolated_faces(tmp_path, monkeypatch):
    monkeypatch.setattr(faces, "USER_DIR", tmp_path / "faces")
    monkeypatch.setattr(faces, "_PREVIEWS", ByteCache())
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    monkeypatch.setattr(overlay, "STATE_DIR", tmp_path)


def test_byte_cache_evicts_by_size_and_recent_use():
    cache = ByteCache(max_entries=3, max_bytes=5)
    cache.put("a", "A", 2)
    cache.put("b", "B", 2)
    assert cache.get("a") == "A"
    cache.put("c", "C", 2)
    assert cache.get("b") is None
    assert cache.info()["bytes"] == 4
    cache.put("a", "Too large", 6)
    assert cache.get("a") is None
    assert cache.info()["bytes"] == 2
    cache.clear()
    assert cache.info()["entries"] == cache.info()["bytes"] == 0


def test_byte_cache_entry_bound_is_independent_of_byte_limit():
    cache = ByteCache(max_entries=2, max_bytes=1000)
    for index in range(10):
        cache.put(index, index, 0)
    assert cache.info()["entries"] == 2
    assert cache.get(7) is None
    assert cache.get(9) == 9


def test_sample_preview_reuses_render_but_returns_independent_images():
    definition = faces.get("builtin:telemetry")
    with patch.object(faces, "compile_layout", wraps=faces.compile_layout) as compile:
        first = faces.preview(definition)
        expected = first.tobytes()
        first.paste("red", (0, 0, first.width, first.height))
        assert faces.preview(definition).tobytes() == expected
    assert compile.call_count == 1


def test_preview_cache_invalidates_on_definition_options_and_size():
    definition = faces.get("builtin:telemetry")
    faces.preview(definition)
    faces.preview(definition, {"accent": "#123456"})
    changed = deepcopy(definition)
    changed["layout"]["widgets"][0]["size"] += 1
    faces.preview(changed)
    faces.preview(definition, size=144)
    assert faces._PREVIEWS.info()["entries"] == 4


def test_preview_cache_stays_under_memory_limit():
    definition = faces.get("builtin:telemetry")
    for index in range(20):
        faces.preview(definition, {"accent": f"#{index:06x}"}, size=480)
    assert faces._PREVIEWS.info()["bytes"] <= 8 * 1024 * 1024
    assert faces._PREVIEWS.info()["entries"] < 20


def test_duplicates_preserve_attribution_and_selected_defaults():
    original = faces.get("builtin:telemetry")
    copy = faces.duplicate("builtin:telemetry", "My telemetry", {"accent": "#123456", "frequency_unit": "MHz"})
    document = faces.get(copy)
    assert copy == "user:telemetry-copy"
    assert document["name"] == "My telemetry"
    assert document["defaults"]["accent"] == "#123456"
    assert document["author"] == original["author"]
    assert document["license"] == original["license"]
    assert faces.get("builtin:telemetry") == original


def test_simultaneous_duplicates_receive_different_ids():
    with ThreadPoolExecutor(max_workers=3) as pool:
        results = list(pool.map(lambda _: faces.duplicate("builtin:minimal-clock"), range(3)))
    assert len(set(results)) == 3
    assert all(faces.get(face_id)["name"] == "Minimal Clock copy" for face_id in results)


def test_cli_duplicate_is_local_and_reset_routes_defaults_to_owner(capsys):
    overlay.save_config({"face_options": {"builtin:telemetry": {"accent": "#123456"}}})
    with patch.object(cli, "_request", return_value={"state": "ready"}) as request:
        assert cli.main(["face", "duplicate", "builtin:telemetry", "--name", "Copy"]) == 0
        assert "user:telemetry-copy" in capsys.readouterr().out
        request.assert_not_called()
        assert faces.get("user:telemetry-copy")["defaults"]["accent"] == "#123456"
        assert cli.main(["face", "reset", "builtin:telemetry"]) == 0
        assert request.call_args.kwargs["options"] == faces.normalize_options(faces.get("builtin:telemetry"))
        assert cli.main(["face", "defaults"]) == 0
        assert request.call_args.kwargs["face_id"] == faces.DEFAULT_FACE_ID
