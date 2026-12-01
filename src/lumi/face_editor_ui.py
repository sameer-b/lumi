"""Visual Face authoring with draggable, snapped anchors and normal form controls."""
from copy import deepcopy

from PIL import ImageQt
from PySide6.QtCore import Qt, QTimer, Signal
from PySide6.QtGui import QColor, QPen, QPixmap
from PySide6.QtWidgets import (
    QAbstractItemView, QCheckBox, QColorDialog, QComboBox, QDialog, QDialogButtonBox,
    QFormLayout, QGraphicsItem, QGraphicsRectItem, QGraphicsScene, QGraphicsView,
    QHBoxLayout, QInputDialog, QLabel, QLineEdit, QListWidget, QPushButton,
    QSpinBox, QTableWidget, QTableWidgetItem, QVBoxLayout, QWidget,
)

from lumi import faces
from lumi.face_editor_model import FaceEditorModel


def _number(text):
    text = text.strip()
    return text if text.startswith('$variable.') else int(text)


class NamedValuesDialog(QDialog):
    def __init__(self, field, values, parent=None):
        super().__init__(parent)
        self.field = field
        self.setWindowTitle('Palette' if field == 'palette' else 'Variables')
        layout = QVBoxLayout(self)
        layout.addWidget(QLabel('Names: lowercase letters, digits, hyphens. Use $palette.name, $variable.name, or ${name} in text.'))
        self.table = QTableWidget(0, 3)
        self.table.setHorizontalHeaderLabels(['Name', 'Value', 'Type'])
        self.table.horizontalHeader().setStretchLastSection(True)
        self.table.cellDoubleClicked.connect(self._pick_color)
        layout.addWidget(self.table)
        for name, value in values.items():
            self.add_row(name, str(value), 'number' if type(value) in (int, float) else 'text')
        row = QHBoxLayout()
        add = QPushButton('Add entry'); remove = QPushButton('Remove selected')
        add.clicked.connect(lambda: self.add_row())
        remove.clicked.connect(lambda: self.table.removeRow(self.table.currentRow()) if self.table.currentRow() >= 0 else None)
        row.addWidget(add); row.addWidget(remove); layout.addLayout(row)
        self.error = QLabel(); self.error.setWordWrap(True); layout.addWidget(self.error)
        buttons = QDialogButtonBox(QDialogButtonBox.StandardButton.Ok | QDialogButtonBox.StandardButton.Cancel)
        buttons.accepted.connect(self._accept); buttons.rejected.connect(self.reject); layout.addWidget(buttons)
        self.resize(640, 360)

    def _pick_color(self, row, column):
        if self.field == 'palette' and column == 1:
            color = QColorDialog.getColor(QColor(self.table.item(row, 1).text()), self, 'Palette color')
            if color.isValid():
                self.table.item(row, 1).setText(color.name().upper())

    def add_row(self, name='', value='', kind='text'):
        if self.table.rowCount() >= 16:
            return
        row = self.table.rowCount(); self.table.insertRow(row)
        self.table.setItem(row, 0, QTableWidgetItem(name)); self.table.setItem(row, 1, QTableWidgetItem(value))
        combo = QComboBox(); combo.addItems(['color'] if self.field == 'palette' else ['text', 'number'])
        combo.setCurrentText(kind); self.table.setCellWidget(row, 2, combo)

    def _accept(self):
        try:
            values = {}
            for row in range(self.table.rowCount()):
                name = self.table.item(row, 0).text().strip()
                value = self.table.item(row, 1).text()
                if name in values:
                    raise ValueError('Names must be unique.')
                if self.table.cellWidget(row, 2).currentText() == 'number':
                    value = float(value)
                    if value.is_integer():
                        value = int(value)
                values[name] = value
            self.values = values
            self.accept()
        except (ValueError, OverflowError) as exc:
            self.error.setText(str(exc))


class _Handle(QGraphicsRectItem):
    def __init__(self, index, position, callback, select, selected):
        super().__init__(-7, -7, 14, 14)
        self.index, self.callback, self.select = index, callback, select
        self.setPos(*position)
        self.setZValue(10)
        self.setPen(QPen(QColor('#FFFFFF'), 2))
        self.setBrush(QColor('#F6A63B' if selected else '#285EAE'))
        self.setFlags(QGraphicsItem.GraphicsItemFlag.ItemIsMovable)
        self.setToolTip(f'Layer {index + 1}: drag anchor to reposition')

    def mousePressEvent(self, event):
        self.start = self.pos()
        self.select(self.index)
        super().mousePressEvent(event)

    def mouseReleaseEvent(self, event):
        super().mouseReleaseEvent(event)
        if self.pos() != self.start:
            x, y = self.pos().x(), self.pos().y()
            # Rebuild the scene only after Qt has finished dispatching this event.
            QTimer.singleShot(0, lambda: self.callback(self.index, x, y))


class _LayerList(QListWidget):
    def keyPressEvent(self, event):
        handler = getattr(self, 'key_handler', None)
        if handler and handler(event, False):event.accept()
        else:super().keyPressEvent(event)


class _Canvas(QGraphicsView):
    def keyPressEvent(self, event):
        handler = getattr(self, 'key_handler', None)
        if handler and handler(event, True):event.accept()
        else:super().keyPressEvent(event)

    def resizeEvent(self, event):
        super().resizeEvent(event)
        self.fitInView(self.sceneRect(), Qt.AspectRatioMode.KeepAspectRatio)


class FaceEditor(QDialog):
    saved = Signal(str, bool)

    def __init__(self, definition, options=None, parent=None, face_id=None):
        super().__init__(parent)
        self.model = FaceEditorModel(definition, options, face_id)
        self.saved_id = None
        self.setWindowTitle('Face editor')
        self.resize(1050, 780)
        root = QVBoxLayout(self)
        hint = QLabel('Drag square anchors to move layers. Save updates this Face; Save and apply also updates your panel.' if self.model.can_overwrite else 'Drag square anchors to move layers. Built-in Faces stay unchanged; save an editable copy, then edit that copy in place.')
        hint.setWordWrap(True); root.addWidget(hint)
        top = QHBoxLayout()
        self.name = QLineEdit(definition['name'] if self.model.can_overwrite else (definition['name'][:58] + ' edit')); self.name.setMaxLength(64)
        top.addWidget(QLabel('Face name' if self.model.can_overwrite else 'Copy name')); top.addWidget(self.name, 1)
        self.grid = QSpinBox(); self.grid.setRange(1, 40); self.grid.setValue(10)
        top.addWidget(QLabel('Snap')); top.addWidget(self.grid)
        for label, action in [('Undo', self.model.undo), ('Redo', self.model.redo)]:
            button = QPushButton(label); button.clicked.connect(lambda checked=False, fn=action: self._action(fn)); top.addWidget(button)
        root.addLayout(top)
        body = QHBoxLayout(); root.addLayout(body, 1)
        self.scene = QGraphicsScene(0, 0, 480, 480, self)
        self.canvas = _Canvas(self.scene); self.canvas.key_handler = self._layer_key; self.canvas.setMinimumSize(340, 340); body.addWidget(self.canvas, 2)
        right = QVBoxLayout(); body.addLayout(right, 1)
        self.layers = _LayerList(); self.layers.key_handler = self._layer_key; self.layers.setSelectionMode(QAbstractItemView.SelectionMode.ExtendedSelection)
        self.layers.currentRowChanged.connect(self._properties); right.addWidget(self.layers)
        add_row = QHBoxLayout()
        self.add_kind = QComboBox(); self.add_kind.addItems(['text', 'bar', 'plate'])
        add_row.addWidget(self.add_kind)
        add = QPushButton('Add layer'); add.clicked.connect(lambda: self._action(lambda: self.model.add(self.add_kind.currentText()), select=len(self.model.widgets)))
        delete = QPushButton('Delete'); delete.clicked.connect(lambda: self._action(lambda: self.model.delete(self._selected())))
        add_row.addWidget(add); add_row.addWidget(delete); right.addLayout(add_row)
        order = QHBoxLayout()
        for label, delta in [('Earlier', -1), ('Later', 1)]:
            button = QPushButton(label); button.clicked.connect(lambda checked=False, d=delta: self._reorder(d)); order.addWidget(button)
        right.addLayout(order)
        self.property_box = QWidget(); self.form = QFormLayout(self.property_box)
        right.addWidget(self.property_box)
        self.fields = {}
        properties = QPushButton('Update layer'); properties.clicked.connect(self._update_layer); right.addWidget(properties)
        group_row = QHBoxLayout()
        for label, action in [('Make group…', self._make_group), ('Insert group…', self._insert_group), ('Expand group', self._ungroup)]:
            button = QPushButton(label); button.clicked.connect(action); group_row.addWidget(button)
        root.addLayout(group_row)
        maps = QHBoxLayout()
        for field, title in [('palette', 'Edit palette…'), ('variables', 'Edit variables…')]:
            button = QPushButton(title); button.clicked.connect(lambda checked=False, f=field: self._named(f)); maps.addWidget(button)
        font_button = QPushButton('Default font…'); font_button.clicked.connect(self._default_font)
        maps.addWidget(font_button)
        backgrounds = QPushButton('Background…'); backgrounds.clicked.connect(self._background)
        maps.addWidget(backgrounds)
        maps.addWidget(QLabel('Time format'))
        self.time_format = QComboBox()
        self.time_format.addItem('24-hour · 14:35', '24h')
        self.time_format.addItem('12-hour · 2:35 PM', '12h')
        self.time_format.currentIndexChanged.connect(lambda: self._action(lambda: self.model.set_time_format(self.time_format.currentData())))
        maps.addWidget(self.time_format)
        maps.addStretch(1); root.addLayout(maps)
        refresh_row = QHBoxLayout()
        refresh_row.addWidget(QLabel('Refresh delay'))
        self.refresh_delay = QSpinBox(); self.refresh_delay.setRange(1, 60)
        self.refresh_delay.setSpecialValueText('Face default'); self.refresh_delay.setSuffix(' s')
        self.refresh_delay.setToolTip('Delay after each completed frame; transfer time is additional.')
        self.refresh_delay.valueChanged.connect(lambda value: self._action(lambda: self.model.set_interval(value if value > 1 else None)))
        refresh_row.addWidget(self.refresh_delay); refresh_row.addStretch(1)
        root.addLayout(refresh_row)
        help_text = QLabel('Canvas: arrows move 1 px; Shift+arrows use Snap spacing. Canvas/layers: Ctrl+↑/↓ reorder; Ctrl+Z / Ctrl+Shift+Z undo/redo.')
        help_text.setWordWrap(True); root.addWidget(help_text)
        self.status = QLabel('Sample preview. Earlier layers are drawn underneath later layers.')
        self.status.setTextFormat(Qt.TextFormat.PlainText); self.status.setWordWrap(True); root.addWidget(self.status)
        actions = QHBoxLayout()
        labels = [('Save', False), ('Save and apply', True)] if self.model.can_overwrite else [('Save copy', False), ('Save copy and apply', True)]
        for label, apply in labels:
            button = QPushButton(label); button.clicked.connect(lambda checked=False, a=apply: self._save(a)); actions.addWidget(button)
        if self.model.can_overwrite:
            copy_button = QPushButton('Save a copy')
            copy_button.clicked.connect(lambda: self._save(False, copy=True))
            actions.addWidget(copy_button)
        close = QPushButton('Close'); close.clicked.connect(self.reject); actions.addWidget(close); root.addLayout(actions)
        self._refresh(0)

    def _layer_key(self, event, canvas):
        key, modifiers = event.key(), event.modifiers()
        ctrl, shift = Qt.KeyboardModifier.ControlModifier, Qt.KeyboardModifier.ShiftModifier
        if modifiers == ctrl and key in (Qt.Key.Key_Up, Qt.Key.Key_Down):
            self._reorder(-1 if key == Qt.Key.Key_Up else 1); return True
        if key == Qt.Key.Key_Z and modifiers in (ctrl, ctrl | shift):
            self._action(self.model.undo if modifiers == ctrl else self.model.redo); return True
        arrows = {Qt.Key.Key_Left:(-1,0), Qt.Key.Key_Right:(1,0), Qt.Key.Key_Up:(0,-1), Qt.Key.Key_Down:(0,1)}
        if canvas and key in arrows and modifiers in (Qt.KeyboardModifier.NoModifier, shift):
            indices = self._selected()
            if not indices:return True
            dx, dy = arrows[key]; step = self.grid.value() if modifiers == shift else 1
            current = self.layers.currentRow()
            self._action(lambda:self.model.nudge(indices, dx*step, dy*step), current)
            for index in indices:
                if 0 <= index < self.layers.count():self.layers.item(index).setSelected(True)
            return True
        return False

    def _selected(self):
        return sorted(self.layers.row(item) for item in self.layers.selectedItems())

    def _action(self, action, select=None):
        row = self.layers.currentRow() if select is None else select
        try:
            action()
            self.status.setText('Preview updated. Save to keep your changes.' if self.model.can_overwrite else 'Preview updated. Save a copy to keep your changes.')
            self._refresh(row)
        except (ValueError, OSError, IndexError) as exc:
            self.status.setText(str(exc))

    def _refresh(self, selected=0):
        self.refresh_delay.blockSignals(True)
        self.refresh_delay.setValue(self.model.document['defaults'].get('update_interval', 1))
        self.refresh_delay.blockSignals(False)
        self.time_format.blockSignals(True)
        self.time_format.setCurrentIndex(self.time_format.findData(self.model.document['defaults'].get('time_format', '24h')))
        self.time_format.blockSignals(False)
        self.layers.blockSignals(True); self.layers.clear()
        for index, widget in enumerate(self.model.widgets):
            label = widget.get('text', widget.get('data', widget.get('group', widget.get('asset', ''))))
            self.layers.addItem(f'{index + 1}. {widget["type"]} {label}')
        selected = max(0, min(selected, len(self.model.widgets) - 1))
        self.layers.setCurrentRow(selected); self.layers.blockSignals(False)
        self._properties(selected)
        self.scene.clear()
        try:
            pixmap = QPixmap.fromImage(ImageQt.ImageQt(faces.preview(self.model.document, size=480)))
            self.scene.addPixmap(pixmap)
        except (ValueError, OSError) as exc:
            self.status.setText(f'Preview unavailable: {exc}')
        pen = QPen(QColor(150, 150, 150, 60)); pen.setWidthF(.5)
        for value in range(40, 480, 40):
            self.scene.addLine(value, 0, value, 480, pen); self.scene.addLine(0, value, 480, value, pen)
        for index, widget in enumerate(self.model.widgets):
            position = widget.get('pos', widget.get('rect', widget.get('offset', [0, 0])))[:2]
            # Variable-based geometry gets a concrete anchor for dragging.
            if any(type(value) is not int for value in position):
                from lumi.face_design import expand
                sample = deepcopy(self.model.document); sample['layout']['widgets'] = [widget]
                concrete = expand(sample)[0]; position = concrete.get('pos', concrete.get('rect', [0, 0]))[:2]
            callback = self._move
            if widget['type'] == 'group':
                from lumi.face_design import expand
                sample = deepcopy(self.model.document); sample['layout']['widgets'] = [widget]
                concrete = expand(sample)[0]
                anchor = concrete.get('pos', concrete.get('rect', [0, 0]))[:2]
                offset = [self.model.document.get('variables', {}).get(v[len('$variable.'):]) if isinstance(v, str) and v.startswith('$variable.') else v for v in widget.get('offset', [0, 0])]
                dx, dy = anchor[0] - offset[0], anchor[1] - offset[1]
                position = anchor
                callback = lambda i, x, y, dx=dx, dy=dy: self._move(i, x - dx, y - dy)
            self.scene.addItem(_Handle(index, position, callback, self.layers.setCurrentRow, index == selected))
        self.canvas.fitInView(self.scene.sceneRect(), Qt.AspectRatioMode.KeepAspectRatio)

    def _move(self, index, x, y):
        self._action(lambda: self.model.move(index, x, y, self.grid.value()), index)
        # Restore a rejected drag's handle to the model position too.
        self._refresh(index)

    def _properties(self, index):
        while self.form.rowCount():
            self.form.removeRow(0)
        self.fields = {}
        if not 0 <= index < len(self.model.widgets):
            return
        for handle in self.scene.items():
            if isinstance(handle, _Handle):
                handle.setBrush(QColor('#F6A63B' if handle.index == index else '#285EAE'))
        widget = self.model.widgets[index]
        kind = widget['type']

        def line(field, value, label=None):
            edit = QLineEdit(str(value)); edit.setMaxLength(120)
            self.fields[field] = edit; self.form.addRow(label or field.capitalize(), edit)

        coords = widget.get('pos', widget.get('rect', widget.get('offset', [0, 0])))
        for field, value in zip(['x', 'y', 'width', 'height'], coords):
            line(field, value)
        if kind == 'text':
            source = QComboBox(); source.addItems(['Static text'] + sorted(faces.ROLES))
            source.setCurrentText(widget.get('data', 'Static text')); self.fields['source'] = source; self.form.addRow('Reading', source)
            line('text', widget.get('text', ''), 'Text / ${variable}')
            line('size', widget.get('size', 30), 'Font pixels')
            line('color', widget.get('color', '#FFFFFF'))
            from lumi import font_catalog
            selector = 'asset:' + widget['font'] if widget.get('font') else 'face'
            font_button = QPushButton(font_catalog.label(selector, self.model.document))
            font_button.clicked.connect(lambda checked=False, i=index: self._layer_font(i))
            self.form.addRow('Font', font_button)
            plate = QCheckBox()
            inherited = self.model.document['defaults'].get('backing_enabled', False) and not widget.get('backing_override', False)
            self._backing_initial_checked = bool(widget.get('plate', False)) or bool(inherited)
            plate.setChecked(self._backing_initial_checked)
            self.fields['plate'] = plate; self.form.addRow('Text backing', plate)
            background_button = QPushButton('Background and border…')
            background_button.clicked.connect(lambda checked=False, i=index: self._layer_background(i))
            self.form.addRow('Individual style', background_button)
        elif kind in ('bar', 'plate'):
            for field, default in ([('fg', '$accent'), ('bg', '#202030')] if kind == 'bar' else [('color', '#101020'), ('alpha', 255)]):
                line(field, widget.get(field, default))
            if kind == 'bar':
                source = QComboBox(); source.addItems(['cpu.load', 'mem.load']); source.setCurrentText(widget['data'])
                self.fields['source'] = source; self.form.addRow('Reading', source)
        elif kind == 'image':
            size = widget['size']; line('width', size[0]); line('height', size[1])
        elif kind == 'group':
            self.form.addRow('Reusable group', QLabel(widget['group']))

    def _update_layer(self):
        index = self.layers.currentRow()
        if index < 0:
            return
        widget = self.model.widgets[index]; kind = widget['type']
        try:
            values = {key: edit.text() for key, edit in self.fields.items() if isinstance(edit, QLineEdit)}
            field = 'offset' if kind == 'group' else ('pos' if kind in ('text', 'image') else 'rect')
            coords = [_number(values['x']), _number(values['y'])]
            if field == 'rect':
                coords += [_number(values['width']), _number(values['height'])]
            changes, remove = {field: coords}, []
            if kind == 'text':
                source = self.fields['source'].currentText()
                changes.update(size=_number(values['size']), color=values['color'])
                if source == 'Static text':
                    changes['text'] = values['text']; remove += ['data', 'format']
                else:
                    changes['data'] = source; remove += ['text']
                    if source != widget.get('data'):
                        remove += ['format']
                changes['plate'] = widget.get('plate', False)
                if self.fields['plate'].isChecked() != self._backing_initial_checked:
                    changes['plate'] = (widget.get('plate') or True) if self.fields['plate'].isChecked() else False
                    changes['backing_override'] = True
            elif kind == 'bar':
                changes.update(fg=values['fg'], bg=values['bg'], data=self.fields['source'].currentText())
            elif kind == 'plate':
                changes.update(color=values['color'], alpha=_number(values['alpha']))
            elif kind == 'image':
                changes['size'] = [_number(values['width']), _number(values['height'])]
            self._action(lambda: self.model.update(index, changes, remove), index)
        except (ValueError, KeyError) as exc:
            self.status.setText(str(exc))

    def _reorder(self, delta):
        index = self.layers.currentRow()
        if index >= 0:
            self._action(lambda: self.model.reorder(index, delta), max(0, min(index + delta, len(self.model.widgets) - 1)))

    def _make_group(self):
        name, ok = QInputDialog.getText(self, 'Reusable group', 'Group name')
        if ok:
            selected = self._selected()
            self._action(lambda: self.model.group(selected, name), min(selected) if selected else 0)

    def _insert_group(self):
        names = list(self.model.document.get('groups', {}))
        if not names:
            self.status.setText('Select adjacent layers and make a group first.'); return
        name, ok = QInputDialog.getItem(self, 'Insert reusable group', 'Group', names, 0, False)
        if ok:
            self._action(lambda: self.model.insert_group(name), len(self.model.widgets))

    def _ungroup(self):
        index = self.layers.currentRow()
        if index >= 0:
            self._action(lambda: self.model.ungroup(index), index)

    def _named(self, field):
        dialog = NamedValuesDialog(field, self.model.document.get(field, {}), self)
        if dialog.exec() == QDialog.DialogCode.Accepted:
            self._action(lambda: self.model.set_named(field, dialog.values))

    def _layer_font(self, index):
        from lumi.font_picker import FontPicker
        picker = FontPicker(self.model.document, parent=self, layer_index=index)
        if picker.exec() == QDialog.DialogCode.Accepted:
            self._action(lambda: self.model.set_layer_font(index, picker.selected, picker.selected_style), index)

    def _default_font(self):
        from lumi.font_picker import FontPicker
        picker = FontPicker(self.model.document, parent=self)
        if picker.exec() == QDialog.DialogCode.Accepted:
            self._action(lambda: self.model.set_font(picker.options))

    def _background(self):
        from lumi.background_ui import BackgroundDialog
        dialog = BackgroundDialog(self.model.document, parent=self)
        if dialog.exec() == QDialog.DialogCode.Accepted:
            self._action(lambda: self.model.set_backgrounds(dialog.options))

    def _layer_background(self, index):
        from lumi.background_ui import BackgroundDialog
        try:
            dialog = BackgroundDialog(self.model.document, parent=self, layer_index=index)
        except (OSError, ValueError, IndexError) as exc:
            self.status.setText(f'Background unavailable: {exc}')
            return
        if dialog.exec() == QDialog.DialogCode.Accepted:
            self._action(lambda: self.model.set_layer_background(index, dialog.layer_plate, dialog.layer_override), index)

    def _save(self, apply, copy=False):
        try:
            self.saved_id = (self.model.save_copy(self.name.text()) if copy else self.model.save(self.name.text()))
        except (ValueError, OSError) as exc:
            self.status.setText(f'Could not save: {exc}'); return
        self.saved.emit(self.saved_id, apply)
        self.accept()
