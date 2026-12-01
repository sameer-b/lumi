from copy import deepcopy
from datetime import datetime
import hashlib
import json
from unittest.mock import Mock,patch

import pytest
from PIL import ImageFont

from lumi import cli,face_assets,faces,font_catalog,overlay,sensors
from lumi.face_editor_model import FaceEditorModel
from lumi.session import PanelSession
from lumi.storage import UnsupportedSchema
from lumi.widgets import DrawContext
from lumi.widgets.fonts import FontResolver


@pytest.fixture
def library(tmp_path,monkeypatch):
    monkeypatch.setattr(face_assets,'ASSET_DIR',tmp_path/'assets')
    monkeypatch.setattr(faces,'USER_DIR',tmp_path/'faces')
    monkeypatch.setattr(overlay,'CONFIG_FILE',tmp_path/'overlay.json')
    monkeypatch.setattr(sensors,'default_sources',lambda: [])
    overlay.save_config({'enabled':False,'layout':'clock'})
    return tmp_path


def test_curated_fonts_have_valid_pinned_files_and_full_licenses():
    entries=font_catalog.entries();assert len(entries)==12
    assert sum(e['bytes'] for e in entries)<4*1024*1024
    for e in entries:
        file=font_catalog.path(e['id']);description=font_catalog.asset(e['id'])
        assert hashlib.sha256(file.read_bytes()).hexdigest()==e['sha256']
        assert e['revision'] in e['source'] and description['license']=='OFL-1.1'
        assert 'SIL OPEN FONT LICENSE' in description['notice'] and len(description['notice'])<=8192
        face_assets.validate_manifest({'lumi-'+e['id']:description})
        f=FontResolver().get(30,{'path':str(file),'sha256':e['sha256'],'bytes':e['bytes'],'style':e['render_style']})
        assert f.getmask('CPU 5.30GHz 55°C').getbbox()


@pytest.mark.parametrize('entry',font_catalog.entries(),ids=lambda e:e['name'])
def test_each_curated_font_renders_and_fits_builtin_face(entry):
    doc=faces.get('builtin:telemetry')
    faces.check_budget(doc,{'font_family':'builtin:'+entry['id']})
    assert faces.preview(doc,{'font_family':'builtin:'+entry['id']}).getbbox()


def test_preview_does_not_write_assets_and_selection_is_portable(library):
    doc=faces.get('builtin:telemetry');before=deepcopy(doc)
    options={'font_family':'builtin:jetbrainsmono'}
    faces.preview(doc,options)
    assert not face_assets.ASSET_DIR.exists() and doc==before
    faces.export_face('builtin:telemetry',library/'font.lumiface',options)
    exported,blobs=face_assets.read_bundle(library/'font.lumiface',faces.validate)
    assert exported['schema_version']==5 and exported['defaults']['font_family'].startswith('asset:')
    assert len(blobs)==1 and 'SIL OPEN FONT LICENSE' in next(iter(exported['assets'].values()))['notice']
    face_id=faces.import_face(library/'font.lumiface')
    # Imported content survives a future package catalog removal.
    with patch.object(font_catalog,'_catalog',return_value={}):
        assert faces.preview(faces.get(face_id)).getbbox()
    assert faces.get('builtin:telemetry')==before


def test_owner_freezes_fonts_but_keeps_reusable_picker_history(library):
    owner=PanelSession();owner.dev=Mock(width=480,height=480);owner.connection_state='ready';owner.playing='video'
    result=owner.apply_face('builtin:telemetry',{'font_family':'builtin:inter'})
    assert result['playing']=='video'
    cfg=overlay.load_config();selection=cfg['face']
    assert selection['definition']['schema_version']==5
    assert selection['options']['font_family'].startswith('asset:')
    assert cfg['face_options']['builtin:telemetry']['font_family']=='builtin:inter'
    assert list(face_assets.ASSET_DIR.glob('*.json'))
    with patch.object(font_catalog,'_catalog',return_value={}):
        assert overlay.get_layout(cfg).render(DrawContext(480,datetime.now(),faces.sample_metrics())).getbbox()
    owner.apply_face('builtin:minimal-clock')
    owner.apply_face('builtin:telemetry')
    assert overlay.load_config()['face']['options']['font_family'].startswith('asset:')
    original=overlay.CONFIG_FILE.read_bytes()
    with patch.object(faces,'SCHEMA_VERSION',4),pytest.raises(UnsupportedSchema):overlay.load_config()
    assert overlay.CONFIG_FILE.read_bytes()==original


def test_layer_font_overrides_global_and_undo_restores(library):
    model=FaceEditorModel(faces.get('builtin:telemetry'),{'font_family':'builtin:inter'})
    before=deepcopy(model.document)
    model.set_layer_font(0,'builtin:jetbrainsmono')
    layout=faces.compile_layout(model.document)
    assert layout.widgets[0].cfg['font_asset']['sha256']==font_catalog.get('jetbrainsmono')['sha256']
    assert layout.widgets[1].cfg['font_asset']['sha256']==font_catalog.get('inter')['sha256']
    model.undo();assert model.document==before
    model.set_layer_font(0,'builtin:orbitron')
    saved=model.save_copy('Mixed fonts');assert faces.get(saved)['assets']


@pytest.mark.parametrize('choice',['/etc/passwd','https://example.invalid/font.ttf','builtin:missing','asset:missing'])
def test_font_selectors_are_bounded_declarative_references(choice):
    with pytest.raises(faces.FaceError):faces.normalize_options(faces.get('builtin:telemetry'),{'font_family':choice})


def test_font_style_affects_cache_and_unknown_style_is_rejected():
    entry=font_catalog.get('sourcecodepro');resolver=FontResolver()
    asset={'path':str(font_catalog.path(entry['id'])),'sha256':entry['sha256'],'bytes':entry['bytes']}
    regular=resolver.get(32,{**asset,'style':'Regular'});default=resolver.get(32,asset)
    assert regular is not default
    assert bytes(regular.getmask('CPU 5300'))!=bytes(default.getmask('CPU 5300'))
    with pytest.raises(faces.FaceError):faces.normalize_options(faces.get('builtin:telemetry'),{'font_family':'builtin:inter','font_style':'__import__'})


def test_picker_search_filter_apply_cancel_are_local(library,qt_app):
    from lumi.font_picker import FontPicker
    from PySide6.QtCore import Qt
    doc=faces.get('builtin:telemetry');picker=FontPicker(doc)
    try:
        assert picker.list.count()==13
        original=deepcopy(picker.options)
        picker.search.setText('jetbrains')
        assert picker.list.count()==1
        assert picker.selected=='builtin:jetbrainsmono'
        assert picker.options['font_family']=='builtin:jetbrainsmono'
        assert not picker.preview.pixmap().isNull() and not face_assets.ASSET_DIR.exists()
        picker._accept();assert picker.result()==1
        picker.search.setText('unavailable-font-name');assert picker.list.count()==0 and not picker.apply_button.isEnabled()
        picker.search.clear();picker.category.setCurrentText('Monospace')
        assert picker.list.count()==5
    finally:picker.deleteLater();qt_app.processEvents()
    cancelled=FontPicker(doc)
    cancelled.search.setText('orbitron');cancelled.reject()
    assert cancelled.result()==0 and faces.get('builtin:telemetry')==doc
    cancelled.deleteLater();qt_app.processEvents()


def test_font_cli_lists_and_exports_bundled_choice(library,capsys):
    assert cli.main(['fonts'])==0
    assert 'builtin:jetbrainsmono' in capsys.readouterr().out
    assert cli.main(['face','export','builtin:telemetry',str(library/'chosen.lumiface'),'--font','builtin:inter'])==0
    doc,_=face_assets.read_bundle(library/'chosen.lumiface',faces.validate)
    assert doc['schema_version']==5 and doc['defaults']['font_family'].startswith('asset:')


def test_corrupted_package_font_fails_before_device_changes(library,monkeypatch):
    from lumi.storage import ConfigError
    directory=library/'broken-font-package';directory.mkdir()
    entry=font_catalog.get('inter')
    (directory/entry['file']).write_bytes(b'broken')
    (directory/entry['license_file']).write_text((font_catalog.FONT_DIR/entry['license_file']).read_text())
    monkeypatch.setattr(font_catalog,'FONT_DIR',directory)
    owner=PanelSession();owner.dev=Mock(width=480,height=480);owner.connection_state='ready';owner.playing='video'
    before=overlay.CONFIG_FILE.read_bytes()
    with pytest.raises(ConfigError,match='changed'):
        owner.apply_face('builtin:telemetry',{'font_family':'builtin:inter'})
    owner.dev.push_overlay_frame.assert_not_called()
    assert overlay.CONFIG_FILE.read_bytes()==before and owner.playing=='video'
