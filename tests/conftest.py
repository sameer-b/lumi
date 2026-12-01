import os

import pytest


@pytest.fixture(autouse=True)
def isolated_desktop_preferences(tmp_path, monkeypatch):
    from lumi import gui_settings, state, gallery_preferences
    monkeypatch.setattr(gui_settings, "CONFIG_FILE", tmp_path / "gui.json")
    monkeypatch.setattr(state, "APPLICATION_FILE", tmp_path / "application.json")
    monkeypatch.setattr(gallery_preferences, "CONFIG_FILE", tmp_path / "gallery.json")


@pytest.fixture(scope="session")
def qt_app():
    os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
    widgets = pytest.importorskip("PySide6.QtWidgets")
    app = widgets.QApplication.instance() or widgets.QApplication([])
    yield app
