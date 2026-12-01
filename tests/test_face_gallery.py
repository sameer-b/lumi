from unittest.mock import Mock, patch

import pytest

from lumi import faces, overlay, sensors


@pytest.fixture
def gallery(qt_app, tmp_path, monkeypatch):
    from PySide6.QtWidgets import QMainWindow
    from lumi.gui import DeviceWorker, MainWindow
    monkeypatch.setattr(faces, "USER_DIR", tmp_path / "faces")
    monkeypatch.setattr(overlay, "CONFIG_FILE", tmp_path / "overlay.json")
    monkeypatch.setattr(overlay, "STATE_DIR", tmp_path)
    overlay.save_config({"enabled": False})
    window = MainWindow.__new__(MainWindow)
    QMainWindow.__init__(window)
    window.worker = DeviceWorker()
    window.worker._attached = True
    window.worker.client = Mock()
    window.worker.client.request.return_value = {"state": "ready", "info": "Test panel", "brightness": 50, "playing": None}
    window._on_overlay_applied = Mock()
    window.worker.face_applying.connect(window._on_face_applying)
    window.worker.face_applied.connect(window._on_face_applied)
    window.worker.face_failed.connect(window._on_face_failed)
    window.setCentralWidget(window._build_faces_page())
    try:
        yield window
    finally:
        window.worker.cancel_pending_faces()
        window._closing = True
        qt_app.processEvents()
        window.deleteLater()
        qt_app.processEvents()


def _select(window, face_id):
    from PySide6.QtCore import Qt
    for index in range(window.face_list.count()):
        if window.face_list.item(index).data(Qt.ItemDataRole.UserRole) == face_id:
            window.face_list.setCurrentRow(index)
            return
    raise AssertionError(face_id)


def test_gallery_has_sample_previews_and_never_applies_on_initial_load(gallery):
    assert gallery.face_list.count() >= 3
    assert not gallery.face_preview.pixmap().isNull()
    gallery.worker.client.request.assert_not_called()


def test_latest_pending_face_replaces_obsolete_clicks(gallery, qt_app):
    busy = []
    gallery.worker.busy.connect(busy.append)
    for face_id in ("builtin:minimal-clock", "builtin:telemetry", "builtin:compact-stats"):
        _select(gallery, face_id)
        gallery._submit_face()
    qt_app.processEvents()
    assert gallery.worker.client.request.call_count == 1
    assert gallery.worker.client.request.call_args.kwargs["face_id"] == "builtin:compact-stats"
    assert "sent to panel" in gallery.face_status.text()
    assert busy == []  # Face transfers do not open the modal operation dialog.


def test_newest_choice_is_sent_after_an_inflight_request(gallery, qt_app):
    applied = []

    def request(operation, **params):
        applied.append(params["face_id"])
        if len(applied) == 1:
            for face_id in ("builtin:telemetry", "builtin:compact-stats"):
                _select(gallery, face_id)
                gallery._submit_face()
        return {"state": "ready", "info": "Test panel", "brightness": 50, "playing": None}

    gallery.worker.client.request.side_effect = request
    _select(gallery, "builtin:minimal-clock")
    gallery._submit_face()
    for _ in range(4):
        qt_app.processEvents()
    assert applied == ["builtin:minimal-clock", "builtin:compact-stats"]
    assert "Compact Stats sent" in gallery.face_status.text()


def test_cancelled_pending_selection_never_reaches_service(gallery, qt_app):
    gallery._submit_face()
    gallery.worker.cancel_pending_faces()
    qt_app.processEvents()
    gallery.worker.client.request.assert_not_called()


def test_unit_and_accent_changes_update_preview_and_request(gallery, qt_app):
    from PySide6.QtGui import QColor
    _select(gallery, "builtin:telemetry")
    before = gallery.face_preview.pixmap().cacheKey()
    gallery.face_unit.setCurrentText("MHz")
    with patch("lumi.gui.QColorDialog.getColor", return_value=QColor("#224466")):
        gallery._choose_face_accent()
    assert gallery.face_preview.pixmap().cacheKey() != before
    qt_app.processEvents()
    options = gallery.worker.client.request.call_args.kwargs["options"]
    assert options["accent"] == "#224466"
    assert options["frequency_unit"] == "MHz"


def test_gallery_does_not_poll_native_sensors(gallery):
    with patch.object(sensors, "default_sources", side_effect=AssertionError("unexpected polling")):
        gallery._reload_faces()
        _select(gallery, "builtin:telemetry")
        gallery._refresh_face_preview()


def test_face_metadata_is_displayed_as_plain_text(gallery):
    from PySide6.QtCore import Qt
    assert gallery.face_description.textFormat() == Qt.TextFormat.PlainText
    assert gallery.face_name.textFormat() == Qt.TextFormat.PlainText


def test_gallery_duplicate_creates_a_copy_without_a_transfer(gallery):
    with patch("lumi.gui.QInputDialog.getText", return_value=("My clock", True)):
        gallery._duplicate_face()
    assert gallery._face_selected.startswith("user:")
    assert gallery.face_name.text() == "My clock"
    gallery.worker.client.request.assert_not_called()


def test_gallery_reset_and_restore_use_defaults_through_existing_queue(gallery, qt_app):
    _select(gallery, "builtin:telemetry")
    gallery._face_options["accent"] = "#123456"
    gallery._reset_face_options()
    qt_app.processEvents()
    assert gallery.worker.client.request.call_args.kwargs["options"]["accent"] == "#6FD8FF"
    gallery._restore_default_face()
    qt_app.processEvents()
    assert gallery.worker.client.request.call_args.kwargs["face_id"] == faces.DEFAULT_FACE_ID


def test_hidden_video_preview_pauses_without_discarding_frames(qt_app):
    from PySide6.QtGui import QPixmap
    from lumi.preview import RoundPreview
    preview = RoundPreview()
    preview._frames = [QPixmap(8, 8), QPixmap(8, 8)]
    preview.set_animation_enabled(False)
    preview._start_frame_timer(100)
    assert not preview._frame_timer.isActive()
    preview.set_animation_enabled(True)
    assert preview._frame_timer.isActive()
    preview.set_animation_enabled(False)
    assert not preview._frame_timer.isActive()
    assert len(preview._frames) == 2
    preview.deleteLater()


def test_editor_save_only_and_apply_use_existing_selection_queue(gallery, qt_app):
    face_id = faces.duplicate('builtin:minimal-clock', 'Edited clock')
    gallery._editor_saved(face_id, False)
    qt_app.processEvents()
    gallery.worker.client.request.assert_not_called()
    assert gallery._face_selected == face_id
    gallery._editor_saved(face_id, True)
    qt_app.processEvents()
    assert gallery.worker.client.request.call_args.args[0] == 'apply_face'
    assert gallery.worker.client.request.call_args.kwargs['face_id'] == face_id


def test_background_dialog_apply_uses_queue_and_cancel_keeps_options(gallery, qt_app):
    from copy import deepcopy
    from PySide6.QtWidgets import QDialog
    _select(gallery, 'builtin:telemetry')
    chosen=faces.normalize_options(gallery._face_catalog[gallery._face_selected],
        {'backing_enabled':True,'backing_color':'#123456','backing_opacity':40})
    with patch('lumi.background_ui.BackgroundDialog') as dialog:
        dialog.return_value.exec.return_value=QDialog.DialogCode.Accepted
        dialog.return_value.options=chosen
        gallery._choose_face_background()
    qt_app.processEvents()
    assert gallery.worker.client.request.call_args.kwargs['options']==chosen
    gallery.worker.client.request.reset_mock()
    before=deepcopy(gallery._face_options)
    with patch('lumi.background_ui.BackgroundDialog') as dialog:
        dialog.return_value.exec.return_value=QDialog.DialogCode.Rejected
        gallery._choose_face_background()
    qt_app.processEvents()
    assert gallery._face_options==before
    gallery.worker.client.request.assert_not_called()
    gallery._reset_face_options();qt_app.processEvents()
    assert 'backing_enabled' not in gallery.worker.client.request.call_args.kwargs['options']


def test_font_picker_apply_queues_once_and_cancel_keeps_selection(gallery,qt_app):
    from copy import deepcopy
    from PySide6.QtWidgets import QDialog
    _select(gallery,'builtin:telemetry')
    selected=faces.normalize_options(gallery._face_catalog[gallery._face_selected],{'font_family':'builtin:jetbrainsmono'})
    with patch('lumi.font_picker.FontPicker') as picker:
        picker.return_value.exec.return_value=QDialog.DialogCode.Accepted
        picker.return_value.options=selected
        gallery._choose_face_font()
    qt_app.processEvents()
    assert gallery.worker.client.request.call_args.kwargs['options']['font_family']=='builtin:jetbrainsmono'
    assert gallery.face_font.text()=='JetBrains Mono'
    gallery.worker.client.request.reset_mock();before=deepcopy(gallery._face_options)
    with patch('lumi.font_picker.FontPicker') as picker:
        picker.return_value.exec.return_value=QDialog.DialogCode.Rejected
        gallery._choose_face_font()
    qt_app.processEvents()
    assert gallery._face_options==before;gallery.worker.client.request.assert_not_called()


def test_time_format_picker_previews_and_queues_one_change(gallery, qt_app):
    _select(gallery, 'builtin:rgb-spectrum')
    before=gallery.face_preview.pixmap().cacheKey()
    assert gallery.face_time.isEnabled()
    gallery.face_time.setCurrentIndex(gallery.face_time.findData('12h'))
    assert gallery.face_preview.pixmap().cacheKey()!=before
    qt_app.processEvents()
    assert gallery.worker.client.request.call_count==1
    assert gallery.worker.client.request.call_args.kwargs['options']['time_format']=='12h'
    _select(gallery,'builtin:telemetry')
    assert not gallery.face_time.isEnabled()


def test_apply_feedback_is_visible_while_queued_and_sending_then_stops(gallery, qt_app):
    assert gallery.face_progress.isHidden()
    assert not gallery._face_feedback_timer.isActive()
    _select(gallery,'builtin:rgb-spectrum')
    gallery._submit_face()
    assert 'Queued: RGB' in gallery.face_status.text()
    assert not gallery.face_progress.isHidden()
    assert not gallery.face_elapsed.isHidden()
    assert gallery._face_feedback_timer.isActive()
    assert gallery.face_progress.minimum()==gallery.face_progress.maximum()==0
    def request(operation,**params):
        assert 'Applying RGB' in gallery.face_status.text()
        assert gallery._face_feedback_timer.isActive()
        return {'state':'ready'}
    gallery.worker.client.request.side_effect=request
    qt_app.processEvents()
    assert 'sent to panel' in gallery.face_status.text()
    assert gallery.face_progress.isHidden() and gallery.face_elapsed.isHidden()
    assert not gallery._face_feedback_timer.isActive()
    assert gallery.face_retry.isHidden()


def test_failed_apply_retry_keeps_exact_failed_choice_after_browsing(gallery,qt_app):
    _select(gallery,'builtin:telemetry')
    gallery.face_unit.setCurrentText('MHz')
    failed_options=dict(gallery._face_options)
    gallery.worker.client.request.side_effect=RuntimeError('Panel is unavailable')
    gallery._submit_face();qt_app.processEvents()
    assert 'Panel is unavailable' in gallery.face_status.text()
    assert not gallery.face_retry.isHidden()
    assert gallery.face_progress.isHidden()
    assert not gallery._face_feedback_timer.isActive()
    _select(gallery,'builtin:rgb-arcade')
    gallery.worker.client.request.side_effect=None
    gallery.face_retry.click()
    assert gallery.face_retry.isHidden()
    qt_app.processEvents()
    assert gallery.worker.client.request.call_args.kwargs['face_id']=='builtin:telemetry'
    assert gallery.worker.client.request.call_args.kwargs['options']==failed_options
    assert 'Telemetry sent to panel' in gallery.face_status.text()


def test_obsolete_completion_cannot_stop_latest_apply_feedback(gallery,qt_app):
    _select(gallery,'builtin:minimal-clock');gallery._submit_face()
    old=gallery._face_generation
    _select(gallery,'builtin:rgb-pulse');gallery._submit_face()
    gallery._on_face_applied(old,'builtin:minimal-clock',{'state':'ready'})
    gallery._on_face_failed(old,'builtin:minimal-clock','obsolete error')
    assert gallery._face_feedback_timer.isActive()
    assert not gallery.face_progress.isHidden()
    assert gallery.face_retry.isHidden()
    assert 'RGB' in gallery.face_status.text()
    qt_app.processEvents()
    assert not gallery._face_feedback_timer.isActive()


def test_offline_saved_face_finishes_feedback_without_retry(gallery,qt_app):
    gallery.worker.client.request.return_value={'state':'disconnected'}
    gallery._submit_face();qt_app.processEvents()
    assert 'Face saved' in gallery.face_status.text()
    assert gallery.face_progress.isHidden() and gallery.face_retry.isHidden()
    assert not gallery._face_feedback_timer.isActive()


def test_elapsed_feedback_uses_monotonic_clock(gallery):
    gallery._face_clock=Mock()
    gallery._face_clock.isValid.return_value=True
    gallery._face_clock.elapsed.return_value=7100
    gallery._update_face_elapsed()
    assert gallery.face_elapsed.text()=='7s elapsed'


def test_editor_updated_defaults_replace_old_history_without_changing_live_snapshot(gallery,qt_app):
    from lumi.face_editor_model import FaceEditorModel
    face_id=faces.duplicate('builtin:minimal-clock','My clock')
    snapshot={'id':face_id,'definition':faces.get(face_id),'options':{'accent':'#123456'}}
    overlay.save_config({'enabled':True,'layout':'face','face':snapshot,
        'face_options':{face_id:{'time_format':'24h','accent':'#123456'},'builtin:telemetry':{'accent':'#ABCDEF'}}})
    before=overlay.load_config()['face']
    model=FaceEditorModel(faces.get(face_id),face_id=face_id)
    model.set_time_format('12h');model.save('My clock')
    gallery._editor_saved(face_id,False)
    qt_app.processEvents()
    gallery.worker.client.request.assert_not_called()
    cfg=overlay.load_config()
    assert cfg['face']==before
    assert face_id not in cfg['face_options']
    assert cfg['face_options']['builtin:telemetry']['accent']=='#ABCDEF'
    assert gallery.face_time.currentData()=='12h'
    gallery._editor_saved(face_id,True);qt_app.processEvents()
    assert gallery.worker.client.request.call_args.kwargs['face_id']==face_id
    assert gallery.worker.client.request.call_args.kwargs['options']['time_format']=='12h'


def test_last_application_timestamp_and_refresh_picker(gallery,qt_app):
    from lumi import state
    state.save_application('face','<b>My clock</b>','user:my-clock')
    record=state.load_application()
    gallery._on_last_application(record)
    assert '<b>My clock</b>' in gallery.face_last_applied.text()
    from PySide6.QtCore import Qt
    assert gallery.face_last_applied.textFormat()==Qt.TextFormat.PlainText
    _select(gallery,'builtin:telemetry')
    gallery.face_interval.setValue(30);qt_app.processEvents()
    assert gallery.worker.client.request.call_args.kwargs['options']['update_interval']==30
    gallery.worker.client.request.reset_mock()
    gallery.face_interval.setValue(1);qt_app.processEvents()
    assert 'update_interval' not in gallery.worker.client.request.call_args.kwargs['options']
    gallery._on_last_application(record,'Disk full')
    assert 'Disk full' in gallery.face_last_applied.text()


def _visible_ids(window):
    from PySide6.QtCore import Qt
    return [window.face_list.item(row).data(Qt.ItemDataRole.UserRole)
            for row in range(window.face_list.count()) if not window.face_list.item(row).isHidden()]


def test_search_matches_multiple_terms_without_rendering_or_applying(gallery, qt_app):
    _select(gallery, 'builtin:color-lagoon')
    with patch.object(gallery, '_face_pixmap', side_effect=AssertionError('Unexpected thumbnail render')):
        gallery.face_search.setText('LAGOON seafoam')
        assert _visible_ids(gallery) == ['builtin:color-lagoon']
        gallery.face_search.setText('not-present-zzzz')
        assert not _visible_ids(gallery)
        assert gallery._face_selected is None
        assert 'No matching faces' in gallery.face_matches.text()
        gallery._submit_face()
    qt_app.processEvents()
    gallery.worker.client.request.assert_not_called()


def test_filters_distinguish_clocks_and_performance_and_preserve_inflight_status(gallery, qt_app):
    gallery.face_filter.setCurrentIndex(gallery.face_filter.findData('clock'))
    visible = _visible_ids(gallery)
    assert 'builtin:minimal-focus' in visible and 'builtin:minimal-paper' in visible
    assert 'builtin:telemetry' not in visible
    _select(gallery, 'builtin:minimal-focus');gallery._submit_face()
    before = gallery.face_status.text()
    gallery.face_filter.setCurrentIndex(gallery.face_filter.findData('performance'))
    assert 'builtin:maximal-command' in _visible_ids(gallery)
    assert 'builtin:minimal-focus' not in _visible_ids(gallery)
    assert gallery.face_status.text() == before
    qt_app.processEvents()
    assert gallery.worker.client.request.call_count == 1
    assert gallery.worker.client.request.call_args.kwargs['face_id'] == 'builtin:minimal-focus'


def test_search_results_keep_options_and_refresh_search_but_explicit_selection_reveals(gallery):
    _select(gallery, 'builtin:color-lagoon')
    gallery._face_options['accent'] = '#123456'
    gallery.face_search.setText('lagoon')
    assert gallery._face_options['accent'] == '#123456'
    gallery._reload_faces()
    assert gallery.face_search.text() == 'lagoon'
    gallery._reload_faces(select='builtin:maximal-festival')
    assert not gallery.face_search.text()
    assert gallery.face_filter.currentData() == 'all'
    assert gallery._face_selected == 'builtin:maximal-festival'


def test_my_faces_filter_and_keyboard_results_focus(gallery, qt_app):
    face_id = faces.duplicate('builtin:minimal-focus', 'Personal quiet clock')
    gallery._reload_faces(select=face_id)
    gallery.face_filter.setCurrentIndex(gallery.face_filter.findData('user'))
    assert _visible_ids(gallery) == [face_id]
    gallery.show();qt_app.processEvents()
    gallery.face_search.setFocus()
    gallery.face_search.returnPressed.emit();qt_app.processEvents()
    assert gallery.face_list.hasFocus()
    gallery.worker.client.request.assert_not_called()
    gallery.hide()


def test_completion_explains_queue_delay_and_compatibility_timing(gallery,qt_app):
    gallery.worker.client.request.return_value={'state':'ready','apply_timing':{'queue_ms':4300,'operation_ms':8100,'transfer_profile':'conservative'}}
    gallery._submit_face();qt_app.processEvents()
    assert 'Sent in 8.1s; waited 4.3s in queue' in gallery.face_status.text()
    assert 'compatibility timing' in gallery.face_status.text()


def test_live_status_uses_selected_bindings_and_releases_the_dialog(gallery):
    _select(gallery,'builtin:telemetry')
    gallery._face_options['sources']={'cpu.freq':'cpu.freq.core7'}
    with patch('lumi.sensor_status_ui.SensorStatusDialog') as dialog:
        gallery._show_face_sensor_status()
    keys=dialog.call_args.args[0]
    assert keys[:2] == ['cpu.freq.core7', 'cpu.freq']  # Selected source, then its explicit fallback.
    dialog.return_value.exec.assert_called_once()
    dialog.return_value._dispose.assert_called_once()
    dialog.return_value.deleteLater.assert_called_once()


def test_favorites_and_tags_persist_filter_and_never_apply_or_rebuild_thumbnails(gallery,qt_app):
    from lumi import gallery_preferences
    _select(gallery,'builtin:color-lagoon')
    with patch.object(gallery,'_face_pixmap',side_effect=AssertionError('Thumbnail rebuilt')):
        gallery.face_favorite.click()
        with patch('lumi.gui.QInputDialog.getText',return_value=('Ocean, Quiet',True)):
            gallery._edit_face_tags()
        gallery.face_favorites_only.setChecked(True)
        assert _visible_ids(gallery)==['builtin:color-lagoon']
        gallery.face_tag_filter.setCurrentIndex(gallery.face_tag_filter.findData('ocean'))
        assert _visible_ids(gallery)==['builtin:color-lagoon']
        gallery.face_search.setText('quiet');assert _visible_ids(gallery)==['builtin:color-lagoon']
        gallery.face_favorite.click();assert not _visible_ids(gallery)
    qt_app.processEvents();gallery.worker.client.request.assert_not_called()
    value=gallery_preferences.load()
    assert not value['favorites'] and value['tags']['builtin:color-lagoon']==['ocean','quiet']
    gallery._reload_faces(select='builtin:color-lagoon')
    assert not gallery.face_favorites_only.isChecked() and not gallery.face_tag_filter.currentData()
    assert gallery.face_tags.toolTip()=='ocean, quiet'


def test_bad_tag_save_preserves_organization_and_apply_feedback(gallery):
    gallery.face_status.setText('Applying already queued')
    with patch('lumi.gui.QInputDialog.getText',return_value=('good',False)):
        gallery._edit_face_tags()
    assert gallery.face_status.text()=='Applying already queued'
    with patch('lumi.gui.QInputDialog.getText',return_value=('x'*25,True)):
        gallery._edit_face_tags()
    assert 'could not be saved' in gallery.face_organization_status.text()
    assert gallery.face_status.text()=='Applying already queued'
    assert not gallery._gallery_preferences['tags']
