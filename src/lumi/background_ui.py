"""Face background controls with local previews and explicit apply/cancel."""
from copy import deepcopy
from PIL import ImageQt
from PySide6.QtCore import Qt
from PySide6.QtGui import QColor, QPixmap
from PySide6.QtWidgets import (QCheckBox, QColorDialog, QDialog, QDialogButtonBox,
    QFormLayout, QHBoxLayout, QLabel, QPushButton, QSpinBox, QVBoxLayout)

from lumi import faces


class BackgroundDialog(QDialog):
    def __init__(self, definition, options=None, parent=None):
        super().__init__(parent)
        self.definition = deepcopy(definition)
        self.original = faces.normalize_options(definition, options)
        self.options = deepcopy(self.original)
        self.setWindowTitle('Overlay background')
        root = QVBoxLayout(self)
        hint = QLabel('Preview changes here, then Apply to keep your background settings.')
        hint.setWordWrap(True); root.addWidget(hint)
        row = QHBoxLayout(); root.addLayout(row)
        self.preview = QLabel(); self.preview.setFixedSize(224, 224); row.addWidget(self.preview)
        form = QFormLayout(); row.addLayout(form)
        self.custom = QCheckBox('Customize readout backings')
        self.custom.setChecked(self.original.get('backing_enabled', False)); form.addRow(self.custom)
        self.backing_color = QPushButton(self.original.get('backing_color', '#0C0E16'))
        self.backing_opacity = QSpinBox(); self.backing_opacity.setRange(0, 100); self.backing_opacity.setSuffix('%')
        self.backing_opacity.setValue(self.original.get('backing_opacity', 100))
        self.background_color = QPushButton(self.original.get('background_color', '#000000'))
        self.background_opacity = QSpinBox(); self.background_opacity.setRange(0, 100); self.background_opacity.setSuffix('%')
        self.background_opacity.setValue(self.original.get('background_opacity', 0))
        form.addRow('Readout color', self.backing_color); form.addRow('Readout opacity', self.backing_opacity)
        form.addRow('Full overlay color', self.background_color); form.addRow('Full overlay opacity', self.background_opacity)
        for button, title in [(self.backing_color, 'Readout background color'), (self.background_color, 'Full overlay color')]:
            button.clicked.connect(lambda checked=False, b=button, t=title: self._choose_color(b, t))
        self.custom.toggled.connect(self._refresh)
        self.backing_opacity.valueChanged.connect(self._refresh); self.background_opacity.valueChanged.connect(self._refresh)
        limitation = QLabel('0% is transparent; 100% is solid. The panel uses a binary visibility mask, so partial opacity may appear solid over video. The preview can differ.')
        limitation.setWordWrap(True); root.addWidget(limitation)
        self.status = QLabel(); self.status.setWordWrap(True); self.status.setTextFormat(Qt.TextFormat.PlainText); root.addWidget(self.status)
        buttons = QDialogButtonBox(QDialogButtonBox.StandardButton.Apply | QDialogButtonBox.StandardButton.Cancel)
        buttons.button(QDialogButtonBox.StandardButton.Apply).clicked.connect(self._accept)
        buttons.rejected.connect(self.reject); root.addWidget(buttons)
        self._refresh()
        self.resize(620, 360)

    def values(self):
        return {**self.original, 'backing_enabled':self.custom.isChecked(),
                'backing_color':self.backing_color.text(), 'backing_opacity':self.backing_opacity.value(),
                'background_color':self.background_color.text(), 'background_opacity':self.background_opacity.value()}

    def _choose_color(self, button, title):
        color = QColorDialog.getColor(QColor(button.text()), self, title)
        if color.isValid():
            button.setText(color.name().upper()); self._refresh()

    def _refresh(self, *args):
        enabled = self.custom.isChecked()
        self.backing_color.setEnabled(enabled); self.backing_opacity.setEnabled(enabled)
        for button in (self.backing_color, self.background_color):
            color = QColor(button.text())
            ink = '#000000' if color.lightness() > 128 else '#FFFFFF'
            button.setStyleSheet(f'background-color: {color.name()}; color: {ink};')
        try:
            image = faces.preview(self.definition, self.values(), 224)
            self.preview.setPixmap(QPixmap.fromImage(ImageQt.ImageQt(image)))
            self.status.setText('Text stays opaque. Disable custom backings to retain the Face’s own styling.')
        except (OSError, ValueError) as exc:
            self.status.setText(f'Preview unavailable: {exc}')

    def _accept(self):
        try:
            self.options = faces.normalize_options(self.definition, self.values())
            faces.check_budget(self.definition, self.options)
        except (OSError, ValueError) as exc:
            self.status.setText(str(exc)); return
        self.accept()
