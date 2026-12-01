from dataclasses import FrozenInstanceError
from datetime import datetime
from types import SimpleNamespace
from unittest.mock import Mock, patch
import gc
import weakref

import pytest
from PIL import Image, ImageDraw

from lumi import faces, media, overlay
from lumi.device import Device
from lumi.lcd.serialize import image_to_BGRA
from lumi.performance import Recorder, recording
from lumi.widgets import DrawContext


class Samples:
    def poll(self):
        pass

    def get(self, key):
        return faces.sample_metrics().get(key)


def _renderer():
    cfg = {"layout": "face", "face": {"definition": faces.get("builtin:telemetry"), "options": {}}}
    return overlay.OverlayRenderer(cfg, metrics=Samples(), log_frames=False)


def _device():
    writes = []
    device = Device.__new__(Device)
    device.width = device.height = 480
    device.lcd = SimpleNamespace(WriteData=writes.append, serial_flush_input=Mock(), serial_flush_output=Mock())
    return device, writes


def _old_packets(image):
    """Wire oracle using the previous color/mask encoders and packet layout."""
    bgra, _ = image_to_BGRA(image)
    mask = overlay.encode_mask(bgra, 480, 480) or b"\x00\x00\x00\x00\x01"
    packets = []
    for command, payload in ((0xCA, bgra), (0xD0, mask + b"\xef\x69")):
        header = bytes([command, 0xEF, 0x69]) + len(payload).to_bytes(4, "big")
        packets.append(header.ljust(250, b"\0"))
        packets.extend(payload[offset:offset + 249].ljust(250, b"\0") for offset in range(0, len(payload), 249))
    return packets


@pytest.mark.parametrize("kind", ["telemetry-mhz", "telemetry-ghz", "empty", "alpha-edges", "rgb"])
def test_raw_and_prepared_sends_match_the_previous_wire_protocol(kind):
    if kind.startswith("telemetry"):
        layout = faces.compile_layout(faces.get("builtin:telemetry"),
                                      {"frequency_unit": "MHz" if kind.endswith("mhz") else "GHz"})
        image = layout.render(DrawContext(480, datetime.now(), faces.sample_metrics()))
    elif kind == "rgb":
        image = Image.new("RGB", (480, 480), (0x12, 0x34, 0xAB))
    else:
        image = Image.new("RGBA", (480, 480))
        if kind == "alpha-edges":
            draw = ImageDraw.Draw(image)
            for index, alpha in enumerate((0, 1, 15, 16, 127, 255)):
                draw.rectangle((index * 70, 100, index * 70 + 40, 300), fill=(10, 20, 30, alpha))
    expected = _old_packets(image)
    frame = overlay.encode_frame(image, 480, 480)
    for value in (image, frame):
        device, writes = _device()
        with patch.object(media, "read_text", return_value="") as read:
            device.push_overlay_frame(value)
        assert writes == expected
        assert [call.args[1] for call in read.call_args_list] == [2., 2., .3, 3.]
        assert all(call.kwargs == {"flush_input": False} for call in read.call_args_list)


def test_renderer_and_real_device_encode_each_changed_frame_once():
    renderer = _renderer()
    device, writes = _device()
    recorder = Recorder()
    with recording(recorder), patch.object(media, "read_text", return_value=""), \
            patch.object(overlay, "encode_mask", wraps=overlay.encode_mask) as encode:
        assert renderer.tick(device)
        assert encode.call_count == 1
        first_writes = len(writes)
        assert not renderer.tick(device)
        assert encode.call_count == 1
        assert len(writes) == first_writes
        renderer.reset()
        assert renderer.tick(device)
        assert encode.call_count == 2
    assert recorder.stages["overlay.mask"]["count"] == 2
    assert recorder.stages["overlay.bgra"]["count"] == 2
    assert recorder.counters["overlay.frames_sent"] == 2


def test_over_budget_frame_is_rejected_before_any_wire_io():
    renderer = _renderer()
    device, writes = _device()
    fragmented = Image.new("RGBA", (480, 480))
    draw = ImageDraw.Draw(fragmented)
    for x in range(0, 480, 4):
        draw.rectangle((x, 0, x + 1, 479), fill="white")
    with patch.object(renderer.layout, "render", return_value=fragmented), \
            patch.object(overlay, "encode_mask", wraps=overlay.encode_mask) as encode:
        assert not renderer.tick(device)
    assert encode.call_count == 1
    assert writes == []
    device.lcd.serial_flush_input.assert_not_called()
    assert renderer._prev is None


def test_prepared_frame_is_an_immutable_snapshot_and_never_reencoded():
    image = Image.new("RGBA", (480, 480), "red")
    frame = overlay.encode_frame(image, 480, 480)
    expected = _old_packets(image)
    image.paste("blue", (0, 0, 480, 480))
    with pytest.raises(FrozenInstanceError):
        frame.mask = b""
    device, writes = _device()
    with patch.object(media, "read_text", return_value=""), \
            patch.object(overlay, "encode_frame", side_effect=AssertionError("re-encoded")):
        device.push_overlay_frame(frame)
    assert writes == expected


def test_renderer_does_not_retain_encoded_payload_between_ticks():
    references = []
    sink = SimpleNamespace(push_overlay_frame=lambda frame: references.append(weakref.ref(frame)))
    renderer = _renderer()
    assert renderer.tick(sink)
    gc.collect()
    assert references and references[0]() is None
    assert renderer._prev is not None  # The existing RGBA diff baseline remains.


@pytest.mark.parametrize("prepared", [False, True])
def test_wrong_sized_overlay_is_rejected_before_commands(prepared):
    image = Image.new("RGBA", (16, 16))
    value = overlay.encode_frame(image, 16, 16) if prepared else image
    device, writes = _device()
    with pytest.raises(ValueError, match="dimensions"):
        device.push_overlay_frame(value)
    assert writes == []
    device.lcd.serial_flush_input.assert_not_called()


@pytest.mark.parametrize("bgra,mask", [(b"\0", b"\0" * 5), (b"\0" * 4, b"\0" * 4)])
def test_truncated_prepared_payloads_are_rejected(bgra, mask):
    with pytest.raises(ValueError):
        overlay.EncodedOverlay(1, 1, bgra, mask)


@pytest.mark.parametrize('kind',['rgb','transparent','alpha-edges'])
def test_responsive_profile_has_identical_packet_bytes(kind):
    image=Image.new('RGBA',(480,480))
    if kind=='rgb':image.paste('red',(0,0,480,480))
    if kind=='alpha-edges':
        draw=ImageDraw.Draw(image)
        for n,alpha in enumerate((0,1,15,16,127,255)):
            draw.rectangle((n*70,100,n*70+40,300),fill=(12,34,56,alpha))
    device,writes=_device();device.size='2.1"';device.lcd.rom_version=89
    with patch.object(media,'read_text',return_value=''),patch.object(media,'read_overlay_ack',return_value=('seq_png_init_sucess',True)):
        device.push_overlay_frame(overlay.encode_frame(image,480,480))
    assert writes==_old_packets(image)
