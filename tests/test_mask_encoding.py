from itertools import product
from datetime import datetime
from unittest.mock import patch

import numpy as np
import pytest

from lumi import faces, overlay
from lumi.lcd.serialize import image_to_BGRA
from lumi.widgets import DrawContext


def reference_mask(bgra, w, h, cap=65000):
    """Previous per-pixel loop, with room for its one-pixel output record."""
    out = bytearray(max(w * h * 4, 5))
    position = length = start = 0
    active = False
    for index in range(w * h):
        if bgra[index * 4 + 3] > 15 and length < cap:
            if not active:
                active = True
                out[position] = (index >> 16) & 255
                out[position + 1] = (index >> 8) & 255
                out[position + 2] = index & 255
                start = position
            length += 1
        elif active:
            out[start + 3] = (length >> 8) & 255
            out[start + 4] = length & 255
            active = False
            length = 0
            position += 5
    if active:
        out[start + 3] = (length >> 8) & 255
        out[start + 4] = length & 255
        position += 5
    return bytes(out[:position])


def _pixels(alpha):
    values = np.zeros((len(alpha), 4), dtype=np.uint8)
    values[:, :3] = (18, 52, 171)
    values[:, 3] = alpha
    return values.tobytes()


def test_exhaustive_short_visibility_patterns_match_reference():
    for size in range(1, 10):
        for pattern in product((0, 255), repeat=size):
            bgra = _pixels(pattern)
            for cap in (1, 2, 7, 65000):
                assert overlay.encode_mask(bgra, size, 1, cap) == reference_mask(bgra, size, 1, cap)


@pytest.mark.parametrize("cap", [1, 2, 7, 65000, 65535])
def test_capped_run_boundaries_preserve_reference_skip(cap):
    for size in (cap - 1, cap, cap + 1, cap + 2, 2 * cap + 1, 2 * (cap + 1), 2 * (cap + 1) + 1):
        bgra = b"\x12\x34\xab\xff" * size
        assert overlay.encode_mask(bgra, size, 1, cap) == reference_mask(bgra, size, 1, cap)
    assert overlay.encode_mask(b"\0\0\0\xff" * (cap + 2), cap + 2, 1, cap)[5:8] == (cap + 1).to_bytes(3, "big")


def test_randomized_alpha_and_colors_match_reference():
    rng = np.random.default_rng(20261130)
    with patch.object(overlay.logger, "warning"):
        for _ in range(40):
            width, height = (int(value) for value in rng.integers(1, 65, size=2))
            pixels = rng.integers(0, 256, size=(width * height, 4), dtype=np.uint8)
            # Exercise many transparent boundaries as well as threshold edges.
            pixels[:, 3] = rng.choice(np.array([0, 1, 15, 16, 127, 255], dtype=np.uint8), size=width * height)
            bgra = pixels.tobytes()
            for cap in (1, 7, 65000):
                assert overlay.encode_mask(bgra, width, height, cap) == reference_mask(bgra, width, height, cap)


def test_full_panel_fragmentation_and_large_indices_match_reference():
    alpha = (np.arange(480 * 480) % 2 * 255).astype(np.uint8)
    bgra = _pixels(alpha)
    with patch.object(overlay.logger, "warning") as warning:
        result = overlay.encode_mask(bgra, 480, 480)
    assert result == reference_mask(bgra, 480, 480)
    assert len(result) == 115200 * 5
    warning.assert_called_once()
    alpha[:] = 0
    alpha[200000:200003] = 255
    assert overlay.encode_mask(_pixels(alpha), 480, 480) == b"\x03\x0d\x40\x00\x03"


def test_builtin_face_masks_match_reference_for_both_units_and_sample_profiles():
    for face_id in ("builtin:telemetry", "builtin:minimal-clock", "builtin:compact-stats"):
        for unit in ("MHz", "GHz"):
            layout = faces.compile_layout(faces.get(face_id), {"frequency_unit": unit})
            for extreme in (False, True):
                image = layout.render(DrawContext(480, datetime.now(), faces.sample_metrics(extreme)))
                bgra, _ = image_to_BGRA(image)
                assert overlay.encode_mask(bgra, 480, 480) == reference_mask(bgra, 480, 480)


@pytest.mark.parametrize("records", [400, 401])
def test_mask_warning_threshold_is_preserved(records):
    with patch.object(overlay.logger, "warning") as warning:
        result = overlay.encode_mask(_pixels([255, 0] * records), records * 2, 1)
    assert len(result) == records * 5
    assert warning.call_count == (1 if records > 400 else 0)


def test_alpha_threshold_and_cross_scanline_runs():
    assert overlay.encode_mask(_pixels(range(256)), 256, 1) == b"\x00\x00\x10\x00\xf0"
    alpha = [0] * 6 + [255] * 5 + [0] * 5
    assert overlay.encode_mask(_pixels(alpha), 8, 2) == b"\x00\x00\x06\x00\x05"


def test_zero_sized_and_single_pixel_masks():
    assert overlay.encode_mask(b"", 0, 0) == b""
    assert overlay.encode_mask(b"\0\0\0\0", 1, 1) == b""
    # The previous output allocation was four bytes, too short for this record.
    assert overlay.encode_mask(b"\0\0\0\xff", 1, 1) == b"\0\0\0\0\1"


@pytest.mark.parametrize("width,height,cap", [(-1, 1, 65000), (1, -1, 65000),
    (0x1000001, 1, 65000), (1, 1, 0), (1, 1, 65536), (1, 1, True)])
def test_invalid_wire_dimensions_and_caps_are_refused(width, height, cap):
    with pytest.raises(ValueError):
        overlay.encode_mask(b"", width, height, cap)


def test_short_buffer_is_rejected_and_trailing_data_is_ignored():
    with pytest.raises(ValueError):
        overlay.encode_mask(b"\0" * 7, 2, 1)
    assert overlay.encode_mask(_pixels([255, 0, 255]), 2, 1) == b"\0\0\0\0\1"
