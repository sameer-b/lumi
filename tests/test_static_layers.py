from datetime import datetime
from types import SimpleNamespace
from unittest.mock import Mock, patch
import os
import time

from PIL import Image

from lumi import faces, overlay, sensors
from lumi.cache import ByteCache
from lumi.layouts import Layout
from lumi.widgets import DrawContext
from lumi.widgets.fonts import FontResolver
from lumi.widgets import primitives


def _layout():
    return Layout.from_spec({"id": "mixed", "widgets": [
        {"type": "plate", "rect": [30, 40, 220, 160], "color": "#123456", "alpha": 110},
        {"type": "text", "text": "CPU", "pos": [120, 90], "size": 26, "plate": {"alpha": 90}},
        {"type": "text", "data": "cpu.freq", "pos": [145, 125], "size": 30, "plate": {"alpha": 180}},
        {"type": "plate", "rect": [125, 115, 110, 55], "color": "#ff0088", "alpha": 70},
    ]})


def test_static_tiles_preserve_full_frame_bytes_and_dynamic_order():
    layout = _layout()
    metrics = faces.sample_metrics()
    ctx = DrawContext(480, datetime.now(), metrics, FontResolver())
    expected = layout.render(ctx, cache_static=False).tobytes()
    static = layout.widgets[1]
    dynamic = layout.widgets[2]
    with patch.object(static, "render", wraps=static.render) as render_static, \
            patch.object(dynamic, "render", wraps=dynamic.render) as render_dynamic:
        assert layout.render(ctx).tobytes() == expected
        assert layout.render(ctx).tobytes() == expected
        assert render_static.call_count == 1
        assert render_dynamic.call_count == 1
    metrics["cpu.freq"].value = 5100
    assert layout.render(ctx).tobytes() == layout.render(ctx, cache_static=False).tobytes()


def test_static_cache_invalidates_style_panel_and_font_context():
    layout = _layout()
    fonts = FontResolver()
    ctx = DrawContext(480, datetime.now(), faces.sample_metrics(), fonts)
    layout.render(ctx)
    layout.widgets[1].cfg["text"] = "Changed"
    assert layout.render(ctx).tobytes() == layout.render(ctx, cache_static=False).tobytes()
    fonts.cache_token = object()
    assert layout.render(ctx).tobytes() == layout.render(ctx, cache_static=False).tobytes()
    smaller = DrawContext(240, datetime.now(), faces.sample_metrics(), fonts)
    assert layout.render(smaller).tobytes() == layout.render(smaller, cache_static=False).tobytes()


def test_static_cache_is_bounded_and_oversized_layers_are_not_copied():
    layout = Layout.from_spec({"id": "large", "widgets": [{"type": "plate", "rect": [0, 0, 480, 480]}]})
    ctx = DrawContext(480, datetime.now(), {}, FontResolver())
    layout.render(ctx)
    assert layout._static.info()["entries"] == 0
    for index in range(80):
        layout.widgets[0].cfg.update(rect=[0, 0, 200, 200], color=f"#{index:06x}")
        layout.render(ctx)
    assert layout._static.info()["bytes"] <= 512 * 1024
    assert layout._static.info()["entries"] <= 64


def test_preview_layout_cache_reuses_compilation_state_and_stays_bounded(monkeypatch):
    cache = ByteCache(max_entries=4, max_bytes=4 * (512 * 1024 + 65536))
    monkeypatch.setattr(overlay, "_preview_layouts", cache)
    monkeypatch.setattr(overlay, "_preview_last_poll", time.monotonic())
    for index in range(8):
        definition = faces.get("builtin:telemetry")
        cfg = {"layout": "face", "face": {"definition": definition, "options": {"accent": f"#{index:06x}"}}}
        overlay.render_layer(cfg, 480, datetime.now())
    assert cache.info()["entries"] <= 4
    assert cache.info()["bytes"] <= cache.max_bytes


def test_image_widget_cache_detects_atomic_replacement_and_has_an_entry_limit(tmp_path, monkeypatch):
    cache = ByteCache(max_entries=2, max_bytes=16 * 1024 * 1024)
    monkeypatch.setattr(primitives, "_IMAGE_CACHE", cache)
    source = tmp_path / "icon.png"
    Image.new("RGBA", (16, 16), "red").save(source)
    widget = primitives.ImageWidget(path=str(source))
    ctx = DrawContext(64, datetime.now(), {})
    first = widget.render(ctx).tobytes()
    replacement = tmp_path / "replacement.png"
    Image.new("RGBA", (16, 16), "blue").save(replacement)
    os.replace(replacement, source)
    assert widget.render(ctx).tobytes() != first
    for index in range(4):
        widget.cfg["size"] = [8 + index, 8 + index]
        widget.render(ctx)
    assert cache.info()["entries"] <= 2


def test_oversized_icon_header_is_rejected_before_decoding(tmp_path):
    source = tmp_path / "icon.png"
    source.write_bytes(b"header")
    image = Mock(size=(4096, 4096), width=4096, height=4096)
    image.__enter__ = Mock(return_value=image)
    image.__exit__ = Mock(return_value=False)
    with patch.object(primitives.Image, "open", return_value=image):
        assert primitives.ImageWidget(path=str(source)).render(DrawContext(480, datetime.now(), {})) is None
    image.convert.assert_not_called()


def test_analog_clock_declares_its_clock_dependencies():
    clock = primitives.AnalogClockWidget()
    assert clock.keys == ["clock.hour", "clock.minute", "clock.second"]
    assert any(isinstance(source, sensors.TimeSource) for source in sensors.sources_for_keys(clock.keys))
    clock.cfg["show_second"] = False
    assert clock.keys == ["clock.hour", "clock.minute"]


def test_text_cache_handles_fallback_missing_values_styles_and_clock_format():
    layout=faces.compile_layout(faces.get('builtin:rgb-pulse'),{'time_format':'12h','sources':{'cpu.freq':'custom.freq'}})
    fonts=FontResolver()
    for n in range(80):
        values=faces.sample_metrics(n%2==0)
        values['clock.time'].text=('00:00','11:59','12:00','23:59')[n%4]
        if n%3==0:values['custom.freq']=sensors.Sample('custom.freq',value=4210+n*31,unit='MHz')
        if n%5==0:values.pop('cpu.freq',None)
        if n%7==0:values.pop('gpu.temp',None)
        ctx=DrawContext(480,datetime.now(),values,fonts)
        assert layout.render(ctx).tobytes()==layout.render(ctx,cache_static=False).tobytes()
    layout.widgets[0].cfg.update(color='#123456',size=35,clock_format='24h')
    assert layout.render(ctx).tobytes()==layout.render(ctx,cache_static=False).tobytes()
    fonts.cache_token=object()
    assert layout.render(ctx).tobytes()==layout.render(ctx,cache_static=False).tobytes()
    small=DrawContext(240,datetime.now(),values,fonts)
    assert layout.render(small).tobytes()==layout.render(small,cache_static=False).tobytes()
    info=layout._static.info()
    assert info['entries']<=64 and info['bytes']<=512*1024


def test_cache_captures_sample_once_even_when_sampler_changes_between_reads():
    layout=Layout.from_spec({'id':'race','strict':True,'widgets':[
        {'type':'text','data':'clock.time','clock_format':'12h','pos':[100,100],'size':32}]})
    class Changing:
        reads=0
        def get(self,key):
            self.reads+=1
            return sensors.Sample(key,text='12:00' if self.reads%2==1 else '00:00')
    metrics=Changing();ctx=DrawContext(240,datetime.now(),metrics,FontResolver())
    reference=DrawContext(240,datetime.now(),{'clock.time':sensors.Sample('clock.time',text='12:00')},ctx.fonts)
    expected=layout.render(reference,cache_static=False).tobytes()
    assert layout.render(ctx).tobytes()==expected
    assert metrics.reads==1
    metrics.reads=0
    assert layout.render(ctx).tobytes()==expected
    assert metrics.reads==1


def test_failing_text_is_not_cached_and_keeps_strict_error_behavior():
    import pytest
    layout=Layout.from_spec({'id':'broken','strict':True,'widgets':[
        {'type':'text','data':'cpu.freq','pos':[100,100],'size':32}]})
    ctx=DrawContext(240,datetime.now(),faces.sample_metrics(),FontResolver())
    with patch.object(layout.widgets[0],'_text_string',side_effect=ValueError('sample failed')):
        with pytest.raises(ValueError,match='sample failed'):layout.render(ctx)
    assert layout._static.info()['entries']==0
    assert layout.render(ctx).tobytes()==layout.render(ctx,cache_static=False).tobytes()
