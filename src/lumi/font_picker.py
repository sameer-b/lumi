"""Searchable offline font picker with previews of the actual Face."""
from copy import deepcopy
from PIL import ImageQt
from PySide6.QtCore import Qt, QSize
from PySide6.QtGui import QFont, QFontDatabase, QPixmap
from PySide6.QtWidgets import (QComboBox,QDialog,QDialogButtonBox,QHBoxLayout,
    QLabel,QLineEdit,QListWidget,QListWidgetItem,QVBoxLayout)

from lumi import faces,font_catalog
from lumi.face_editor_model import FaceEditorModel

_QT_FAMILIES={}


class FontPicker(QDialog):
    def __init__(self, definition, options=None, parent=None, layer_index=None):
        super().__init__(parent)
        self.definition=deepcopy(definition);self.layer_index=layer_index
        self.original=faces.normalize_options(definition,options)
        self.options=deepcopy(self.original)
        if layer_index is None:
            self.selected=self.original.get('font_family','face')
            self.selected_style=self.original.get('font_style','file-default')
        else:
            widget=definition['layout']['widgets'][layer_index]
            self.selected='asset:'+widget['font'] if widget.get('font') else 'face'
            self.selected_style=widget.get('font_style','file-default')
        self._initial_selector,self._initial_style=self.selected,self.selected_style
        self.setWindowTitle('Choose text font');self.resize(800,580)
        root=QVBoxLayout(self)
        hint=QLabel('Choose a default text font. Individual layer fonts stay in place; use the editor to change them.' if layer_index is None else 'Choose a font for this text layer. Face default inherits the Face’s text font.')
        hint.setWordWrap(True);root.addWidget(hint)
        search=QHBoxLayout();root.addLayout(search)
        self.search=QLineEdit();self.search.setPlaceholderText('Search fonts…');self.search.setClearButtonEnabled(True)
        self.category=QComboBox();self.category.addItems(['All fonts','Monospace','Sans','Display','Face fonts'])
        search.addWidget(self.search,1);search.addWidget(self.category)
        row=QHBoxLayout();root.addLayout(row,1)
        self.list=QListWidget();self.list.setMinimumWidth(300);self.list.setSpacing(4);row.addWidget(self.list,1)
        right=QVBoxLayout();row.addLayout(right)
        self.preview=QLabel();self.preview.setFixedSize(300,300);right.addWidget(self.preview)
        self.name=QLabel();self.name.setWordWrap(True);self.name.setTextFormat(Qt.TextFormat.PlainText);right.addWidget(self.name)
        self.credit=QLabel();self.credit.setWordWrap(True);self.credit.setTextFormat(Qt.TextFormat.PlainText);right.addWidget(self.credit)
        self.status=QLabel('');self.status.setWordWrap(True);self.status.setTextFormat(Qt.TextFormat.PlainText);root.addWidget(self.status)
        buttons=QDialogButtonBox(QDialogButtonBox.StandardButton.Apply|QDialogButtonBox.StandardButton.Cancel)
        self.apply_button=buttons.button(QDialogButtonBox.StandardButton.Apply);self.apply_button.clicked.connect(self._accept)
        buttons.rejected.connect(self.reject);root.addWidget(buttons)
        self._entries=[dict(selector='face',name='Face default',category='Face fonts')]
        for entry in font_catalog.entries():
            self._entries.append(dict(selector='builtin:'+entry['id'],name=entry['name'],category=entry['category'],entry=entry))
        for name,asset in definition.get('assets',{}).items():
            if asset['kind']=='font':
                label=font_catalog.label('asset:'+name,definition)
                self._entries.append(dict(selector='asset:'+name,name=label if label.startswith('Face font:') else label+' (Face font)',category='Face fonts',asset=asset))
        self.search.textChanged.connect(self._populate);self.category.currentTextChanged.connect(self._populate)
        self.list.currentItemChanged.connect(self._selection)
        self._populate()

    def _populate(self,*args):
        preferred=self.selected;query=self.search.text().casefold();category=self.category.currentText()
        self.list.blockSignals(True);self.list.clear();selected=None
        for info in self._entries:
            if query not in (info['name']+' '+info['category']).casefold() or (category!='All fonts' and info['category']!=category):continue
            item=QListWidgetItem(info['name']+'\n0123456789 · CPU GHz °C');item.setData(Qt.ItemDataRole.UserRole,info)
            item.setSizeHint(QSize(290,62))
            entry=info.get('entry')
            if entry:
                try:
                    if entry['sha256'] not in _QT_FAMILIES:
                        registered=QFontDatabase.addApplicationFont(str(font_catalog.path(entry['id'])))
                        families=QFontDatabase.applicationFontFamilies(registered) if registered>=0 else []
                        _QT_FAMILIES[entry['sha256']]=families[0] if families else ''
                    if _QT_FAMILIES[entry['sha256']]:
                        font=QFont(_QT_FAMILIES[entry['sha256']]);font.setPixelSize(17);font.setWeight(QFont.Weight.Normal);item.setFont(font)
                except (OSError,ValueError):pass
            self.list.addItem(item)
            if info['selector']==preferred:selected=item
        self.list.setCurrentItem(selected or self.list.item(0));self.list.blockSignals(False)
        self.apply_button.setEnabled(self.list.currentItem() is not None)
        self._selection(self.list.currentItem(),None)

    def _selection(self,item,previous):
        if item is None:
            self.status.setText('No matching fonts. Try another search or category.');return
        info=item.data(Qt.ItemDataRole.UserRole);self.selected=info['selector']
        self.selected_style=self._initial_style if self.selected==self._initial_selector else font_catalog.style(self.selected,self.definition)
        self.name.setText(info['name'])
        asset=info.get('asset')
        self.credit.setText('Bundled offline · SIL Open Font License 1.1' if info.get('entry') else
                            (f"{asset['author']} · {asset['license']}" if asset else 'Use the Face’s own fonts.'))
        try:
            if self.layer_index is None:
                options=deepcopy(self.original)
                if self.selected=='face':
                    options.pop('font_family',None);options.pop('font_style',None)
                else:options.update(font_family=self.selected,font_style=self.selected_style)
                self.options=faces.normalize_options(self.definition,options)
                image=faces.preview(self.definition,self.options,300)
            else:
                model=FaceEditorModel(self.definition,self.original)
                model.set_layer_font(self.layer_index,self.selected,self.selected_style)
                image=faces.preview(model.document,size=300)
            self.preview.setPixmap(QPixmap.fromImage(ImageQt.ImageQt(image)))
            self.status.setText('Sample readings at your Face’s text sizes. Apply keeps this choice; Cancel leaves it unchanged.')
            self.apply_button.setEnabled(True)
        except (OSError,ValueError) as exc:
            self.status.setText(str(exc));self.apply_button.setEnabled(False)

    def _accept(self):
        try:
            if self.layer_index is None:faces.check_budget(self.definition,self.options)
            else:
                model=FaceEditorModel(self.definition,self.original)
                model.set_layer_font(self.layer_index,self.selected,self.selected_style)
                faces.check_budget(model.document)
        except (OSError,ValueError) as exc:
            self.status.setText(str(exc));return
        self.accept()
