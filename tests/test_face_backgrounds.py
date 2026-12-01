from copy import deepcopy
from datetime import datetime
import json
from unittest.mock import Mock, patch

import pytest
import numpy as np

from lumi import cli, faces, overlay, sensors
from lumi.face_editor_model import FaceEditorModel
from lumi.session import PanelSession
from lumi.storage import UnsupportedSchema
from lumi.widgets import DrawContext


@pytest.fixture
def library(tmp_path, monkeypatch):
    monkeypatch.setattr(sensors,'default_sources',lambda: [])
    monkeypatch.setattr(faces,'USER_DIR',tmp_path/'faces')
    monkeypatch.setattr(overlay,'CONFIG_FILE',tmp_path/'overlay.json')
    overlay.save_config({'enabled':False,'layout':'clock'})
    return tmp_path


def plain():
    doc=faces.get('builtin:minimal-clock')
    doc['layout']['widgets']=[{'type':'text','text':'LABEL','pos':[240,240],'size':30,'color':'#FFFFFF',
                              'plate':{'color':'#102030','alpha':255,'pad':10,'radius':0}}]
    return doc


def render(doc,options=None):
    return faces.compile_layout(doc,options).render(DrawContext(480,datetime.now(),faces.sample_metrics()))


def test_backing_color_opacity_preserves_geometry_text_and_source():
    doc=plain();before=deepcopy(doc)
    layout=faces.compile_layout(doc,{'backing_enabled':True,'backing_color':'#FF0000','backing_opacity':50})
    assert layout.widgets[0].cfg['plate']=={'color':'#FF0000','alpha':128,'pad':10,'radius':0}
    frame=layout.render(DrawContext(480,datetime.now(),faces.sample_metrics()))
    pixels=list(map(tuple,np.asarray(frame).reshape(-1,4)))
    assert (255,0,0,128) in pixels
    assert (255,255,255,255) in pixels
    assert doc==before
    clear=render(doc,{'backing_enabled':True,'backing_opacity':0})
    assert (255,255,255,255) in list(map(tuple,np.asarray(clear).reshape(-1,4)))
    assert len([p for p in np.asarray(clear).reshape(-1,4) if p[3]]) < len([p for p in pixels if p[3]])


def test_retired_full_tint_migrates_to_text_without_covering_panel():
    doc=plain()
    assert render(doc).tobytes()==render(doc,{'background_opacity':0}).tobytes()
    options=faces.normalize_options(doc,{'background_color':'#204060','background_opacity':50})
    assert options['backing_enabled'] and options['backing_color']=='#204060' and options['backing_opacity']==50
    assert 'background_color' not in options and 'background_opacity' not in options
    frame=render(doc,options)
    assert frame.getpixel((0,0))==(0,0,0,0)
    assert len(faces.compile_layout(doc,options).widgets)==1
    assert (32,64,96,128) in list(map(tuple,np.asarray(frame).reshape(-1,4)))
    faces.check_budget(doc,options)
    unchanged=render(doc,{'backing_enabled':False,'backing_color':'#FF0000','backing_opacity':0})
    assert unchanged.tobytes()==render(doc).tobytes()


def test_retired_full_color_never_overrides_an_explicit_text_backing():
    doc=plain()
    options=faces.normalize_options(doc,{'backing_enabled':True,'backing_color':'#00FF00','backing_opacity':75,
                                        'background_color':'#FF0000','background_opacity':100})
    assert options['backing_color']=='#00FF00' and options['backing_opacity']==75
    assert render(doc,options).getpixel((0,0))==(0,0,0,0)


@pytest.mark.parametrize('option',[
    {'backing_enabled':1},{'backing_color':'red'},{'background_color':'$accent'},
    {'background_opacity':101},{'backing_opacity':-1},{'backing_opacity':True},
    {'background_opacity':50.5},{'background_opacity':float('nan')},
    {'backing_enabled':0,'background_opacity':50},
])
def test_invalid_background_options_rejected(option):
    with pytest.raises(faces.FaceError):faces.normalize_options(plain(),option)


def test_old_defaults_unchanged_and_new_exports_use_guarded_schema(library):
    doc=faces.get('builtin:telemetry')
    assert set(faces.normalize_options(doc))=={'accent','frequency_unit','sources'}
    options={'backing_enabled':True,'backing_color':'#123456','backing_opacity':40,'background_opacity':20}
    faces.export_face('builtin:telemetry',library/'shared.json',options)
    saved=json.loads((library/'shared.json').read_text())
    assert saved['schema_version']==4
    assert 'background_opacity' not in saved['defaults'] and 'background_color' not in saved['defaults']
    imported=faces.import_face(library/'shared.json')
    assert render(faces.get(imported)).tobytes()==render(doc,options).tobytes()
    duplicate=faces.duplicate('builtin:telemetry',options=options)
    assert faces.get(duplicate)['defaults']['backing_opacity']==40
    assert faces.get('builtin:telemetry')==doc
    with patch.object(faces,'SCHEMA_VERSION',3),pytest.raises(UnsupportedSchema):faces.validate(saved)


def test_editor_retains_backgrounds_and_undo(library):
    model=FaceEditorModel(plain(),{'backing_enabled':True,'backing_opacity':30})
    assert model.document['schema_version']==4
    model.set_backgrounds({'backing_enabled':True,'backing_opacity':60})
    assert model.document['defaults']['backing_opacity']==60
    model.undo();assert model.document['defaults']['backing_opacity']==30
    saved=model.save_copy('Background copy')
    assert faces.get(saved)['defaults']['backing_opacity']==30


def test_apply_background_is_snapshotted_with_schema_guard_and_keeps_media(library):
    owner=PanelSession();owner.dev=Mock(width=480,height=480);owner.connection_state='ready';owner.playing='video'
    result=owner.apply_face('builtin:telemetry',{'backing_enabled':True,'backing_opacity':50})
    assert result['playing']=='video'
    cfg=overlay.load_config();assert cfg['face']['definition']['schema_version']==4
    assert cfg['face']['options']['backing_opacity']==50
    original=overlay.CONFIG_FILE.read_bytes()
    with patch.object(faces,'SCHEMA_VERSION',3),pytest.raises(UnsupportedSchema):overlay.load_config()
    assert overlay.CONFIG_FILE.read_bytes()==original


def test_cli_passes_backgrounds_and_exports_without_service(library):
    with patch.object(cli,'_request',return_value={'state':'ready'}) as request:
        assert cli.main(['face','apply','builtin:telemetry','--backing-color','#123456','--backing-opacity','25'])==0
    selected=request.call_args.kwargs['options']
    assert selected['backing_enabled'] and selected['backing_opacity']==25
    assert cli.main(['face','export','builtin:telemetry',str(library/'cli.json'),'--backing-color','#112233','--backing-opacity','30'])==0
    assert json.loads((library/'cli.json').read_text())['schema_version']==4


def test_dialog_previews_locally_preserves_cancel_and_validates_apply(qt_app):
    from lumi.background_ui import BackgroundDialog
    doc=plain();original=deepcopy(doc)
    dialog=BackgroundDialog(doc)
    try:
        before=dialog.preview.pixmap().cacheKey()
        dialog.custom.setChecked(True);dialog.backing_opacity.setValue(30)
        assert dialog.preview.pixmap().cacheKey()!=before
        assert doc==original
        assert dialog.options==faces.normalize_options(doc) # Preview has not committed.
        dialog._accept()
        assert dialog.options['backing_opacity']==30
        assert 'background_opacity' not in dialog.options
        assert not hasattr(dialog,'background_opacity') and not hasattr(dialog,'background_color')
    finally:
        dialog.deleteLater();qt_app.processEvents()


def test_schema_four_groups_keep_authoring_data_with_background_defaults():
    doc=plain();doc.update(schema_version=3,groups={'label':doc['layout']['widgets']},variables={},palette={})
    doc['layout']['widgets']=[{'type':'group','group':'label','offset':[0,0]}]
    selected=faces.with_options(doc,{'backing_enabled':True,'backing_opacity':50})
    assert selected['schema_version']==4 and selected['groups']==doc['groups']
    faces.check_budget(selected)


def test_full_panel_cli_flags_are_removed():
    with pytest.raises(SystemExit) as exc:
        cli.main(['face','apply','builtin:telemetry','--background-opacity','50'])
    assert exc.value.code==2
