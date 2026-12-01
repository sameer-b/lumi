from copy import deepcopy
from datetime import datetime, timedelta
from unittest.mock import Mock, patch

import pytest

from lumi import faces, overlay, state, sensors
from lumi.face_editor_model import FaceEditorModel
from lumi.session import PanelSession
from lumi.storage import UnsupportedSchema
from lumi.widgets import DrawContext
from lumi.widgets.primitives import TextWidget


@pytest.fixture
def library(tmp_path,monkeypatch):
    monkeypatch.setattr(faces,'USER_DIR',tmp_path/'faces')
    monkeypatch.setattr(overlay,'CONFIG_FILE',tmp_path/'overlay.json')
    monkeypatch.setattr(sensors,'default_sources',lambda: [])
    overlay.save_config({'enabled':False})
    return tmp_path


def test_individual_backgrounds_override_shared_style_and_can_be_removed(library):
    model=FaceEditorModel(faces.get('builtin:telemetry'),{'backing_enabled':True,'backing_color':'#112233','backing_opacity':50})
    first={'color':'#123456','alpha':80,'pad':12,'radius':25,'border_color':'#FF0000','border_width':2}
    second={'color':'#654321','alpha':200,'pad':4,'radius':8,'border_color':'#00FF00','border_width':1}
    model.set_layer_background(0,first);model.set_layer_background(1,second)
    compiled=faces.compile_layout(model.document)
    assert compiled.widgets[0].cfg['plate']==first
    assert compiled.widgets[1].cfg['plate']==second
    assert compiled.widgets[2].cfg['plate']['color']=='#112233'
    before=deepcopy(model.document)
    model.set_layer_background(0,False)
    assert faces.compile_layout(model.document).widgets[0].cfg['plate'] is False
    model.undo();assert model.document==before
    saved=model.save_copy('Individual styles')
    faces.export_face(saved,library/'styled.json')
    imported=faces.import_face(library/'styled.json')
    assert faces.get(imported)['schema_version']==7
    assert faces.compile_layout(faces.get(imported)).widgets[0].cfg['plate']==first
    with patch.object(faces,'SCHEMA_VERSION',6),pytest.raises(UnsupportedSchema):
        faces.validate(before)


def test_fill_opacity_border_color_and_padding_are_independent():
    widget=TextWidget(text='Hi',pos=[100,100],size=30,plate={'color':'#0000FF','alpha':80,'pad':10,'radius':0,'border_color':'#FF0000','border_width':2})
    image=widget.render(DrawContext(200,datetime.now(),{}))
    box=image.getbbox()
    assert image.getpixel((100,box[1]))==(255,0,0,255)
    assert image.getpixel((100,box[1]+5))==(0,0,255,80)
    widget.cfg['plate']['alpha']=0
    transparent=widget.render(DrawContext(200,datetime.now(),{}))
    assert transparent.getpixel((100,box[1]))==(255,0,0,255)
    assert transparent.getpixel((100,box[1]+5))[3]==0


@pytest.mark.parametrize('field,value',[('pad',65),('radius',121),('border_width',13),('border_width',-1),('border_color','red')])
def test_layer_geometry_is_validated_before_commit(field,value):
    model=FaceEditorModel(faces.get('builtin:telemetry'));before=deepcopy(model.document)
    plate={'color':'#000000','alpha':100,'pad':4,'radius':10,'border_width':1,'border_color':'#FFFFFF'}
    plate[field]=value
    with pytest.raises(faces.FaceError):model.set_layer_background(0,plate)
    assert model.document==before


def test_shared_geometry_only_applies_when_explicitly_enabled():
    doc=faces.get('builtin:telemetry')
    options={'backing_enabled':True,'backing_padding':16,'backing_radius':30,'backing_border_width':3,'backing_border_color':'#FF00FF'}
    widget=faces.compile_layout(doc,options).widgets[0]
    assert widget.cfg['plate']['pad']==16 and widget.cfg['plate']['border_width']==3
    options['backing_shape_enabled']=False
    old=faces.compile_layout(doc,options).widgets[0]
    assert old.cfg['plate']['pad']==7 and 'border_width' not in old.cfg['plate']


def test_interval_persists_in_history_exports_and_old_reader_guard(library):
    owner=PanelSession();owner.dev=Mock(width=480,height=480);owner.connection_state='ready'
    owner.apply_face('builtin:telemetry',{'update_interval':30})
    cfg=overlay.load_config()
    assert cfg['face']['definition']['schema_version']==7
    assert cfg['face_options']['builtin:telemetry']['update_interval']==30
    assert owner.renderer.layout.interval==30
    assert owner.sensor_hub._active_interval==30
    original=overlay.CONFIG_FILE.read_bytes()
    with patch.object(faces,'SCHEMA_VERSION',6),pytest.raises(UnsupportedSchema):overlay.load_config()
    assert overlay.CONFIG_FILE.read_bytes()==original
    owner.sensor_hub.close()
    faces.export_face('builtin:telemetry',library/'delay.json',{'update_interval':60})
    assert faces.get(faces.import_face(library/'delay.json'))['defaults']['update_interval']==60
    model=FaceEditorModel(faces.get('builtin:minimal-clock'))
    model.set_interval(10);model.set_interval(None)
    assert faces.compile_layout(model.document).interval==2
    model.undo();assert faces.compile_layout(model.document).interval==10


@pytest.mark.parametrize('value',[0,1,61,True,None,float('nan')])
def test_invalid_intervals_are_rejected(value):
    with pytest.raises(faces.FaceError):faces.normalize_options(faces.get('builtin:minimal-clock'),{'update_interval':value})


def test_success_is_timestamped_but_offline_and_failed_saves_are_not(library):
    owner=PanelSession();owner.dev=Mock(width=480,height=480);owner.connection_state='ready'
    result=owner.apply_face('builtin:telemetry')
    record=result['last_applied']
    assert record['name']=='Telemetry' and record['id']=='builtin:telemetry'
    assert datetime.fromisoformat(record['applied_at']).utcoffset()==timedelta(0)
    owner.dev=None;owner.connection_state='disconnected'
    owner.apply_face('builtin:minimal-clock')
    assert state.load_application()==record
    owner.dev=Mock(width=480,height=480);owner.connection_state='ready'
    with patch.object(state,'save_application',side_effect=OSError('Disk full')):
        result=owner.apply_face('builtin:minimal-clock')
    assert result['state']=='ready' and 'Disk full' in result['activity_error']
    assert state.load_application()==record
    assert overlay.load_config()['face']['id']=='builtin:minimal-clock'
    owner.sensor_hub.close()


def test_per_layer_dialog_keeps_unmodified_opacity_exact(library,qt_app):
    from lumi.background_ui import BackgroundDialog
    model=FaceEditorModel(faces.get('builtin:telemetry'))
    plate={'color':'#123456','alpha':195,'pad':7,'radius':12,'border_color':'#FFFFFF','border_width':1}
    model.set_layer_background(0,plate)
    dialog=BackgroundDialog(model.document,layer_index=0)
    try:
        assert callable(dialog.geometry)
        assert dialog._plate()['alpha']==195
        dialog.backing_opacity.setValue(30);dialog.padding.setValue(14);dialog.border_width.setValue(2)
        dialog._accept()
        assert dialog.result()==1 and dialog.layer_override
        assert dialog.layer_plate['alpha']==round(255*.3)
        assert dialog.layer_plate['pad']==14
    finally:dialog.deleteLater();qt_app.processEvents()


def test_editing_size_does_not_override_inherited_background(library,qt_app):
    from lumi.face_editor_ui import FaceEditor
    doc=faces.get('builtin:telemetry');doc['layout']['widgets'][0]['plate']=False
    editor=FaceEditor(doc,{'backing_enabled':True,'backing_color':'#ABCDEF'})
    try:
        assert editor.fields['plate'].isChecked()
        editor.fields['size'].setText('42');editor._update_layer()
        widget=editor.model.widgets[0]
        assert not widget.get('backing_override',False)
        assert faces.compile_layout(editor.model.document).widgets[0].cfg['plate']['color']=='#ABCDEF'
        editor.fields['plate'].setChecked(False);editor._update_layer()
        assert faces.compile_layout(editor.model.document).widgets[0].cfg['plate'] is False
    finally:editor.deleteLater();qt_app.processEvents()
