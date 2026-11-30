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
