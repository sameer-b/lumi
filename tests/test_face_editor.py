from copy import deepcopy
from unittest.mock import Mock

import pytest

from lumi import faces
from lumi.face_editor_model import FaceEditorModel


@pytest.fixture
def model(tmp_path, monkeypatch):
    monkeypatch.setattr(faces, 'USER_DIR', tmp_path / 'faces')
    return FaceEditorModel(faces.get('builtin:telemetry'))


def test_failed_edits_are_atomic_and_history_is_bounded(model):
    before = deepcopy(model.document)
    with pytest.raises(faces.FaceError):
        model.update(0, {'size': 10000})
    assert model.document == before
    assert not model.past
    for i in range(60):
        model.update(0, {'size': 20 + i})
    assert len(model.past) == model.HISTORY_ENTRIES
    last = deepcopy(model.document)
    model.undo(); assert model.document != last
    model.redo(); assert model.document == last
    model.undo(); model.update(0, {'size': 22}); assert not model.future


def test_snapping_reorder_groups_and_roundtrip_save_preserve_original(model):
    builtin = faces.get('builtin:telemetry')
    model.move(0, 214, 156, 10)
    assert model.widgets[0]['pos'] == [210, 160]
    with pytest.raises(faces.FaceError):
        model.group([0, 2], 'stats')
    model.group([0, 1], 'stats')
    assert model.widgets[0]['type'] == 'group'
    model.insert_group('stats')
    assert model.widgets[-1]['group'] == 'stats'
    model.ungroup(len(model.widgets) - 1)
    assert model.widgets[-1]['type'] == 'text'
    model.set_named('palette', {'heading': '#112233'})
    model.set_named('variables', {'title': 'CPU'})
    copy_id = model.save_copy('My stats')
    again = model.save_copy('Other stats')
    assert copy_id != again
    assert faces.get(copy_id)['groups']['stats'] == model.document['groups']['stats']
    assert faces.get(copy_id)['author'] == builtin['author']
    assert faces.get('builtin:telemetry') == builtin


def test_removing_last_widget_or_referenced_variables_is_rejected(model):
    model.set_named('variables', {'size': 30})
    model.update(0, {'size': '$variable.size'})
    with pytest.raises(faces.FaceError):
        model.set_named('variables', {})
    with pytest.raises(faces.FaceError):
        model.delete(range(len(model.widgets)))
    assert len(model.widgets) > 0


def test_editor_controls_update_preview_save_and_do_not_touch_service(model, qt_app):
    from lumi.face_editor_ui import FaceEditor
    editor = FaceEditor(model.document)
    saved = Mock(); editor.saved.connect(saved)
    try:
        initial = editor.model.widgets[0]['pos']
        editor._move(0, 203, 197)
        assert editor.model.widgets[0]['pos'] == [200, 200]
        assert editor.model.widgets[0]['pos'] != initial
        editor.fields['size'].setText('42')
        editor._update_layer()
        assert editor.model.widgets[0]['size'] == 42
        editor.fields['size'].setText('10000')
        editor._update_layer()
        assert editor.model.widgets[0]['size'] == 42
        assert 'Font size' in editor.status.text()
        editor.name.setText('Saved visually')
        editor._save(False)
        saved.assert_called_once_with(editor.saved_id, False)
        assert faces.get(editor.saved_id)['name'] == 'Saved visually'
    finally:
        editor.deleteLater(); qt_app.processEvents()


def test_palette_variable_dialog_and_rejected_drag_recover(model, qt_app):
    from lumi.face_editor_ui import FaceEditor, NamedValuesDialog
    editor = FaceEditor(model.document)
    dialog = NamedValuesDialog('variables', {}, editor)
    try:
        dialog.add_row('size', '24', 'number'); dialog._accept()
        assert dialog.values == {'size': 24}
        original = deepcopy(editor.model.widgets[0])
        editor._move(0, -100, 240)
        assert editor.model.widgets[0] == original
        editor._action(lambda: editor.model.add('plate'), select=len(editor.model.widgets))
        assert editor.model.widgets[-1]['type'] == 'plate'
        assert not editor.scene.itemsBoundingRect().isEmpty()
    finally:
        editor.deleteLater(); qt_app.processEvents()


def test_user_face_can_save_repeatedly_in_place_and_explicitly_copy(model):
    original=model.save_copy('My stats')
    editing=FaceEditorModel(faces.get(original),face_id=original)
    assert editing.can_overwrite
    editing.update(0,{'size':42})
    assert editing.save('My updated stats')==original
    editing.update(0,{'size':44})
    assert editing.save('My updated stats')==original
    assert faces.get(original)['layout']['widgets'][0]['size']==44
    assert len(list(faces.USER_DIR.glob('*.json')))==1
    copy_id=editing.save_copy('Alternate stats')
    assert copy_id!=original
    assert faces.get(original)['name']=='My updated stats'


def test_stale_editor_and_deleted_original_never_overwrite_saved_work(model):
    original=model.save_copy('Shared stats')
    first=FaceEditorModel(faces.get(original),face_id=original)
    stale=FaceEditorModel(faces.get(original),face_id=original)
    first.update(0,{'size':42});first.save('Shared stats')
    stale.update(0,{'size':46})
    with pytest.raises(faces.FaceError,match='changed since'):
        stale.save('Stale stats')
    assert faces.get(original)['layout']['widgets'][0]['size']==42
    (faces.USER_DIR/(original[5:]+'.json')).unlink()
    with pytest.raises(faces.FaceError,match='missing or moved'):
        first.save('Deleted stats')
    assert first.save_copy('Recovered draft').startswith('user:')


def test_failed_in_place_write_preserves_original(model,monkeypatch):
    original=model.save_copy('My stats')
    path=faces.USER_DIR/(original[5:]+'.json');before=path.read_bytes()
    editing=FaceEditorModel(faces.get(original),face_id=original)
    editing.update(0,{'size':42})
    def fail(*args,**kwargs):raise OSError('Disk full')
    monkeypatch.setattr(faces,'atomic_bytes',fail)
    with pytest.raises(OSError,match='Disk full'):editing.save('Updated')
    assert path.read_bytes()==before


def test_editor_save_and_apply_keeps_user_identity(model,qt_app):
    from lumi.face_editor_ui import FaceEditor
    original=model.save_copy('My stats')
    editor=FaceEditor(faces.get(original),face_id=original)
    saved=Mock();editor.saved.connect(saved)
    try:
        assert editor.name.text()=='My stats'
        editor.fields['size'].setText('40');editor._update_layer()
        editor._save(True)
        saved.assert_called_once_with(original,True)
        assert faces.get(original)['layout']['widgets'][0]['size']==40
    finally:
        editor.deleteLater();qt_app.processEvents()


def test_in_place_save_rejects_builtin_and_id_changes(model):
    builtin=faces.get('builtin:telemetry')
    with pytest.raises(faces.FaceError,match='Only user-created'):
        faces.replace_user('builtin:telemetry',builtin,builtin)
    original=model.save_copy('My stats')
    changed=faces.get(original);changed['id']='different'
    with pytest.raises(faces.FaceError,match='cannot change'):
        faces.replace_user(original,changed,faces.get(original))


def test_multi_layer_nudging_is_one_transaction_and_invalid_move_keeps_all_layers(model):
    from copy import deepcopy
    original=deepcopy(model.document)
    model.nudge([0,1],1,2)
    assert model.widgets[0]['pos'][0]==original['layout']['widgets'][0]['pos'][0]+1
    model.undo();assert model.document==original
    model.redo();before=deepcopy(model.document)
    with pytest.raises(ValueError):model.nudge([0,1],9999,0)
    assert model.document==before


def test_editor_keyboard_scopes_nudging_reorder_and_text_fields(qt_app):
    from PySide6.QtCore import Qt
    from PySide6.QtTest import QTest
    from lumi.face_editor_ui import FaceEditor
    editor=FaceEditor(faces.get('builtin:telemetry'))
    try:
        editor.show();qt_app.processEvents();editor.canvas.setFocus()
        x=editor.model.widgets[0]['pos'][0]
        QTest.keyClick(editor.canvas,Qt.Key.Key_Right)
        assert editor.model.widgets[0]['pos'][0]==x+1
        QTest.keyClick(editor.canvas,Qt.Key.Key_Right,Qt.KeyboardModifier.ShiftModifier)
        assert editor.model.widgets[0]['pos'][0]==x+11
        QTest.keyClick(editor.canvas,Qt.Key.Key_Z,Qt.KeyboardModifier.ControlModifier)
        assert editor.model.widgets[0]['pos'][0]==x+1
        first=editor.model.widgets[0].copy()
        QTest.keyClick(editor.layers,Qt.Key.Key_Down,Qt.KeyboardModifier.ControlModifier)
        assert editor.model.widgets[1]==first and editor.layers.currentRow()==1
        field=editor.fields['x'];field.setFocus();before=deepcopy(editor.model.document)
        QTest.keyClick(field,Qt.Key.Key_Left)
        assert editor.model.document==before
    finally:editor.reject();editor.deleteLater();qt_app.processEvents()
