"""Shared and per-text-layer background controls with safe sample previews."""
from copy import deepcopy
from datetime import datetime
from PIL import ImageQt, Image, ImageDraw
from PySide6.QtCore import Qt
from PySide6.QtGui import QColor, QPixmap
from PySide6.QtWidgets import (QCheckBox, QColorDialog, QDialog, QDialogButtonBox,
    QFormLayout, QHBoxLayout, QLabel, QPushButton, QSpinBox, QVBoxLayout)

from lumi import faces
from lumi.face_editor_model import FaceEditorModel
from lumi.widgets import DrawContext, PLATE_ALPHA, PLATE_RGB


class BackgroundDialog(QDialog):
    def __init__(self, definition, options=None, parent=None, layer_index=None):
        super().__init__(parent)
        self.definition = deepcopy(definition)
        self.original = faces.normalize_options(definition, options)
        self.options = deepcopy(self.original)
        self.layer_index = layer_index
        self.layer_plate = False
        self.layer_override = False
        layer = layer_index is not None
        self.setWindowTitle('Text layer background' if layer else 'Shared text backgrounds')
        root = QVBoxLayout(self)
        hint = QLabel('Style only the selected text layer. Other readouts keep their own settings.' if layer else
            'Shared styling affects text without individual overrides. For separate clock/CPU styles, open Edit face, select a text layer and choose Background.')
        hint.setWordWrap(True); root.addWidget(hint)
        row = QHBoxLayout(); root.addLayout(row)
        self.preview = QLabel(); self.preview.setFixedSize(224, 224); row.addWidget(self.preview)
        form = QFormLayout(); row.addLayout(form)
        values = self._layer_defaults() if layer else {
            'color': self.original.get('backing_color', '#0C0E16'),
            'alpha': round(self.original.get('backing_opacity', 100)*255/100),
            'pad': self.original.get('backing_padding', 6), 'radius': self.original.get('backing_radius', 12),
            'border_color': self.original.get('backing_border_color', '#FFFFFF'),
            'border_width': self.original.get('backing_border_width', 0)}
        self._initial_alpha = values['alpha']
        self._initial_opacity = round(values['alpha']*100/255)
        self.custom = QCheckBox('Use individual styling' if layer else 'Customize shared readout backings')
        self.custom.setChecked(bool(self.definition['layout']['widgets'][layer_index].get('backing_override', False)) if layer else self.original.get('backing_enabled', False))
        form.addRow(self.custom)
        self.background_visible = QCheckBox('Show background')
        self.background_visible.setChecked(values.get('visible', True))
        if layer:form.addRow(self.background_visible)
        self.custom_geometry = QCheckBox('Customize geometry and border')
        self.custom_geometry.setChecked(layer or self.original.get('backing_shape_enabled', False))
        if not layer:form.addRow(self.custom_geometry)
        self.backing_color = QPushButton(values['color'])
        self.border_color = QPushButton(values['border_color'])
        self.backing_opacity = self._spin(0, 100, self._initial_opacity, '%')
        self.padding = self._spin(0, 64, values['pad'], ' px')
        self.radius = self._spin(0, 120, values['radius'], ' px')
        self.border_width = self._spin(0, 12, values['border_width'], ' px')
        for label, control in [('Background color', self.backing_color), ('Fill opacity', self.backing_opacity),
                ('Padding', self.padding), ('Corner radius', self.radius), ('Border color', self.border_color), ('Border thickness', self.border_width)]:
            form.addRow(label, control)
        for button, title in [(self.backing_color, 'Text background color'), (self.border_color, 'Text border color')]:
            button.clicked.connect(lambda checked=False, b=button, t=title: self._choose_color(b, t))
        for control in (self.custom, self.background_visible, self.custom_geometry):control.toggled.connect(self._refresh)
        for control in (self.backing_opacity, self.padding, self.radius, self.border_width):control.valueChanged.connect(self._refresh)
        limitation = QLabel('Fill opacity affects the background; text and borders remain solid. The panel uses a visibility mask, so partial opacity can differ from this preview.')
        limitation.setWordWrap(True); root.addWidget(limitation)
        self.status = QLabel(); self.status.setWordWrap(True); self.status.setTextFormat(Qt.TextFormat.PlainText); root.addWidget(self.status)
        buttons = QDialogButtonBox(QDialogButtonBox.StandardButton.Apply | QDialogButtonBox.StandardButton.Cancel)
        buttons.button(QDialogButtonBox.StandardButton.Apply).clicked.connect(self._accept)
        buttons.rejected.connect(self.reject); root.addWidget(buttons)
        self._refresh(); self.resize(680, 440)

    @staticmethod
    def _spin(low, high, value, suffix):
        spin = QSpinBox(); spin.setRange(low, high); spin.setValue(value); spin.setSuffix(suffix)
        return spin

    def _layer_defaults(self):
        widget = self.definition['layout']['widgets'][self.layer_index]
        if widget['type'] != 'text':raise faces.FaceError('Select a text layer.')
        sample = deepcopy(self.definition); sample['layout']['widgets'] = [widget]
        concrete = faces.compile_layout(sample, self.original).widgets[0]
        plate = concrete.cfg.get('plate', False)
        data = dict(plate) if isinstance(plate, dict) else {}
        ctx = DrawContext(480, datetime.now(), faces.sample_metrics(), faces._FONTS)
        text = concrete._text_string(ctx)[0]
        font = ctx.fonts.get(concrete.cfg.get('size', 30), concrete.cfg.get('font_asset'))
        box = ImageDraw.Draw(Image.new('RGBA',(1,1))).textbbox((0,0), text, font=font)
        height = box[3]-box[1]
        return {'visible': bool(plate), 'color': data.get('color', PLATE_RGB),
                'alpha': data.get('alpha', PLATE_ALPHA), 'pad': data.get('pad', max(6,int(height*.42))),
                'radius': data.get('radius',max(10,height//2)), 'border_color': data.get('border_color','#FFFFFF'),
                'border_width': data.get('border_width',0)}

    def values(self):
        result = {**self.original, 'backing_enabled':self.custom.isChecked(),
                  'backing_color':self.backing_color.text(), 'backing_opacity':self.backing_opacity.value()}
        if self.custom_geometry.isChecked():
            result.update(backing_shape_enabled=True, backing_padding=self.padding.value(), backing_radius=self.radius.value(),
                          backing_border_color=self.border_color.text(), backing_border_width=self.border_width.value())
        elif set(faces.BACKING_SHAPE).intersection(self.original):
            result['backing_shape_enabled'] = False
        return result

    def _plate(self):
        if not self.custom.isChecked():
            return deepcopy(self.definition['layout']['widgets'][self.layer_index].get('plate', False))
        if not self.background_visible.isChecked():return False
        opacity = self.backing_opacity.value()
        alpha = self._initial_alpha if opacity == self._initial_opacity else round(opacity*255/100)
        return {'color':self.backing_color.text(), 'alpha':alpha, 'pad':self.padding.value(), 'radius':self.radius.value(),
                'border_color':self.border_color.text(), 'border_width':self.border_width.value()}

    def _model(self):
        model = FaceEditorModel(self.definition, self.original)
        model.set_layer_background(self.layer_index, self._plate(), self.custom.isChecked())
        return model

    def _choose_color(self, button, title):
        color = QColorDialog.getColor(QColor(button.text()), self, title)
        if color.isValid():button.setText(color.name().upper()); self._refresh()

    def _refresh(self, *args):
        enabled = self.custom.isChecked()
        self.background_visible.setEnabled(enabled); self.custom_geometry.setEnabled(enabled)
        paint = enabled and (self.background_visible.isChecked() or self.layer_index is None)
        for control in (self.backing_color, self.backing_opacity):control.setEnabled(paint)
        for control in (self.padding, self.radius, self.border_color, self.border_width):control.setEnabled(paint and self.custom_geometry.isChecked())
        for button in (self.backing_color, self.border_color):
            color = QColor(button.text()); ink = '#000000' if color.lightness()>128 else '#FFFFFF'
            button.setStyleSheet(f'background-color: {color.name()}; color: {ink};')
        try:
            image = (faces.preview(self._model().document, size=224) if self.layer_index is not None else
                     faces.preview(self.definition, self.values(), 224))
            self.preview.setPixmap(QPixmap.fromImage(ImageQt.ImageQt(image)))
            self.status.setText('Apply keeps these settings; Cancel preserves your previous style.')
        except (OSError, ValueError) as exc:self.status.setText(f'Preview unavailable: {exc}')

    def _accept(self):
        try:
            if self.layer_index is not None:
                model = self._model(); faces.check_budget(model.document)
                self.layer_plate = self._plate(); self.layer_override = self.custom.isChecked()
            else:
                self.options = faces.normalize_options(self.definition, self.values())
                faces.check_budget(self.definition, self.options)
        except (OSError, ValueError) as exc:self.status.setText(str(exc)); return
        self.accept()
