"""Explicitly opened, asynchronous community catalog browser."""
from concurrent.futures import ThreadPoolExecutor

from PIL import ImageQt
from PySide6.QtCore import QTimer, Qt, Signal
from PySide6.QtGui import QPixmap
from PySide6.QtWidgets import QDialog, QHBoxLayout, QLabel, QListWidget, QPushButton, QVBoxLayout

from lumi import community


class CommunityBrowser(QDialog):
    imported = Signal(str, bool)

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setWindowTitle('Community Faces'); self.resize(760, 540)
        self._executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix='lumi-community')
        self._future = None; self.record = None; self._closed = False
        layout = QVBoxLayout(self)
        intro = QLabel('Curated Faces contributed through the Lumi repository. Browsing downloads previews; importing adds a local copy. Panel application uses the normal service queue.')
        intro.setWordWrap(True); layout.addWidget(intro)
        body = QHBoxLayout(); layout.addLayout(body, 1)
        self.entries = QListWidget(); self.entries.currentRowChanged.connect(self._selected); body.addWidget(self.entries, 1)
        details = QVBoxLayout(); body.addLayout(details, 1)
        self.image = QLabel(); self.image.setMinimumSize(300, 300); self.image.setAlignment(Qt.AlignmentFlag.AlignCenter); details.addWidget(self.image)
        self.credit = QLabel(); self.credit.setTextFormat(Qt.TextFormat.PlainText); self.credit.setWordWrap(True); details.addWidget(self.credit)
        self.status = QLabel('Loading catalog…'); self.status.setTextFormat(Qt.TextFormat.PlainText); self.status.setWordWrap(True); layout.addWidget(self.status)
        row = QHBoxLayout()
        self.refresh = QPushButton('Refresh catalog'); self.refresh.clicked.connect(self._refresh)
        self.add = QPushButton('Import'); self.add.clicked.connect(lambda: self._install(False))
        self.apply = QPushButton('Import and apply'); self.apply.clicked.connect(lambda: self._install(True))
        close = QPushButton('Close'); close.clicked.connect(self.reject)
        for button in (self.refresh, self.add, self.apply, close):
            row.addWidget(button)
        layout.addLayout(row)
        self._timer = QTimer(self); self._timer.setInterval(50); self._timer.timeout.connect(self._poll)
        self.finished.connect(self._shutdown)
        self._refresh()

    def _start(self, kind, fn, *args):
        if self._closed or self._future is not None:
            return
        self._kind = kind; self._future = self._executor.submit(fn, *args)
        self._buttons(); self._timer.start()

    def _buttons(self):
        idle = self._future is None
        self.refresh.setEnabled(idle)
        valid = idle and self.record is not None and self.entries.currentRow() >= 0
        self.add.setEnabled(valid); self.apply.setEnabled(valid)

    def _refresh(self):
        self.status.setText('Fetching a pinned catalog revision…')
        self._start('index', community.refresh)

    def _entry(self):
        if self.record is not None and self.entries.currentRow() >= 0:
            return self.record['index']['faces'][self.entries.currentRow()]
        return None

    def _selected(self, index):
        entry = self._entry()
        if entry is None:
            self._buttons(); return
        self.credit.setText(f'{entry["name"]}\n{entry["description"]}\n{entry["author"]} · {entry["license"]}')
        self.image.clear()
        if self._future is None:
            self._preview_id = entry['id']
            self.status.setText('Downloading and validating sample preview…')
            self._start('preview', community.preview, self.record, entry)

    def _install(self, apply):
        entry = self._entry()
        if entry is None or self._future is not None:
            return
        self._apply = apply
        self.status.setText('Verifying and importing Face…')
        self._start('install', community.install, self.record, entry)

    def _poll(self):
        if self._closed or self._future is None or not self._future.done():
            return
        self._timer.stop(); future, self._future = self._future, None
        kind = self._kind
        try:
            result = future.result()
            if kind == 'index':
                self.record, message = result
                self._catalog_message = message
                self.entries.blockSignals(True); self.entries.clear()
                for entry in self.record['index']['faces']:
                    self.entries.addItem(entry['name'])
                self.entries.setCurrentRow(0); self.entries.blockSignals(False)
                self.status.setText(message)
                self._selected(0)
            elif kind == 'preview':
                entry = self._entry()
                if entry is not None and entry['id'] == self._preview_id:
                    self.image.setPixmap(QPixmap.fromImage(ImageQt.ImageQt(result)))
                    self.status.setText(self._catalog_message + '\nVerified sample preview. Import to add this Face locally.')
                else:
                    self._selected(self.entries.currentRow())
            else:
                self.imported.emit(result, self._apply)
                self.accept()
        except Exception as exc:
            self.status.setText(f'Community Face operation failed: {exc}')
            # A selection made during a failed preview should still be attempted.
            entry = self._entry()
            if kind == 'preview' and entry is not None and entry['id'] != self._preview_id:
                self._selected(self.entries.currentRow())
        self._buttons()

    def reject(self):
        if self._future is not None and self._kind == 'install':
            self.status.setText('Finishing the accepted import…'); return
        super().reject()

    def _shutdown(self, *args):
        self._closed = True; self._timer.stop()
        self._executor.shutdown(wait=False, cancel_futures=True)
