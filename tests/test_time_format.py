from copy import deepcopy
from datetime import datetime
from unittest.mock import Mock, patch

import pytest

from lumi import cli, faces, font_catalog, overlay, sensors
from lumi.face_editor_model import FaceEditorModel
from lumi.session import PanelSession
from lumi.storage import UnsupportedSchema
from lumi.widgets import DrawContext
from lumi.sensors import Sample


@pytest.mark.parametrize('raw,expected', [('00:00','12:00 AM'), ('01:05','1:05 AM'),
    ('11:59','11:59 AM'), ('12:00','12:00 PM'), ('13:05','1:05 PM'), ('23:59','11:59 PM')])
def test_12_hour_clock_handles_midnight_noon_and_periods(raw, expected):
    doc = faces.get('builtin:minimal-clock')
    ctx = DrawContext(480, datetime.now(), {'clock.time': Sample('clock.time', text=raw)})
    assert faces.compile_layout(doc, {'time_format':'12h'}).widgets[0]._text_string(ctx)[0] == expected
    assert faces.compile_layout(doc, {'time_format':'24h'}).widgets[0]._text_string(ctx)[0] == raw


@pytest.mark.parametrize('choice', ['AM', 'PM', '%I:%M', None, [], True])
def test_invalid_time_formats_are_rejected(choice):
    with pytest.raises(faces.FaceError, match='Time format'):
        faces.normalize_options(faces.get('builtin:minimal-clock'), {'time_format':choice})


def test_clock_faces_fit_all_fonts_in_12_hour_mode():
    from lumi.face_design import expand
    catalog, _ = faces.catalog()
    for key, doc in catalog.items():
        if not key.startswith('builtin:') or not any(w.get('data')=='clock.time' for w in expand(doc)):
            continue
        for font in font_catalog.entries():
            options = {'time_format':'12h', 'font_family':'builtin:'+font['id']}
            faces.check_budget(doc, options)
            layout = faces.compile_layout(doc, options)
            for widget in layout.widgets:
                if widget.data != 'clock.time':continue
                ctx = DrawContext(480, datetime.now(), {'clock.time': Sample('clock.time', text='23:59')})
                cfg = deepcopy(widget.cfg)
                cfg.pop('clock_format')
                from lumi.widgets.primitives import TextWidget
                old = TextWidget(data='clock.time', **cfg).render(ctx).getbbox()
                new = widget.render(ctx).getbbox()
                # Optional author backings have size-dependent padding; tolerate a pixel of rounding.
                assert new[2]-new[0] <= old[2]-old[0]+2, (key,font['id'],old,new)


@pytest.fixture
def library(tmp_path, monkeypatch):
    monkeypatch.setattr(faces, 'USER_DIR', tmp_path/'faces')
    monkeypatch.setattr(overlay, 'CONFIG_FILE', tmp_path/'overlay.json')
    monkeypatch.setattr(sensors, 'default_sources', lambda: [])
    overlay.save_config({'enabled':False})
    return tmp_path


def test_time_choice_persists_in_owner_history_bundle_and_editor_undo(library):
    owner=PanelSession();owner.dev=Mock(width=480,height=480);owner.connection_state='ready';owner.playing='video'
    owner.apply_face('builtin:minimal-clock', {'time_format':'12h'})
    cfg=overlay.load_config()
    assert cfg['face']['definition']['schema_version']==6
    assert cfg['face_options']['builtin:minimal-clock']['time_format']=='12h'
    before=overlay.CONFIG_FILE.read_bytes()
    with patch.object(faces,'SCHEMA_VERSION',5),pytest.raises(UnsupportedSchema):overlay.load_config()
    assert overlay.CONFIG_FILE.read_bytes()==before
    owner.apply_face('builtin:telemetry');owner.apply_face('builtin:minimal-clock')
    assert overlay.load_config()['face']['options']['time_format']=='12h'
    faces.export_face('builtin:minimal-clock',library/'clock.lumiface',{'time_format':'12h'})
    imported=faces.import_face(library/'clock.lumiface')
    assert faces.get(imported)['defaults']['time_format']=='12h'
    model=FaceEditorModel(faces.get('builtin:minimal-clock'))
    model.set_time_format('12h');assert model.document['defaults']['time_format']=='12h'
    model.undo();assert 'time_format' not in model.document['defaults']
    assert cli.main(['face','export','builtin:minimal-clock',str(library/'cli.lumiface'),'--time-format','12h'])==0
