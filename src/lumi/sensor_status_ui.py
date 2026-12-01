"""Opt-in live sensor diagnostics; bounded asynchronous owner reads, no USB work."""
from concurrent.futures import ThreadPoolExecutor
import time

from PySide6.QtCore import QEvent, QTimer
from PySide6.QtGui import QColor
from PySide6.QtWidgets import QDialog, QDialogButtonBox, QLabel, QTreeWidget, QTreeWidgetItem, QVBoxLayout

from lumi.sensor_hub import decode_samples
from lumi.service import ServiceClient


def reading_rows(keys, reply):
    data = reply.get('samples', {})
    samples = decode_samples(data if isinstance(data, dict) else {})
    rows = []
    for key in keys:
        sample = samples.get(key) if reply.get('available') else None
        if sample is None:
            rows.append((key, '—', 'Waiting or unavailable', 'missing'))
        else:
            value = sample.text or f'{sample.value:.1f} {sample.unit}'.strip()
            if sample.age_s is None:
                freshness = 'Freshness unavailable'
            else:
                freshness = f"{'Delayed' if sample.stale else 'Updated'} · {sample.age_s:.1f}s ago"
            rows.append((key, value, freshness, 'stale' if sample.stale else 'current'))
    return rows


class SensorStatusDialog(QDialog):
    def __init__(self, keys, parent=None):
        super().__init__(parent)
        self.keys = tuple(dict.fromkeys(keys))
        if len(self.keys) > 64:
            raise ValueError('Live status supports at most 64 channels.')
        self.setWindowTitle('Live sensor status')
        self.resize(650, 360)
        root = QVBoxLayout(self)
        hint = QLabel('Readings use the selected Face’s data sources. Updates stop when this window is hidden. Opening it temporarily refreshes sensor samples more often.')
        hint.setWordWrap(True); root.addWidget(hint)
        self.table = QTreeWidget(); self.table.setHeaderLabels(['Source', 'Reading', 'Freshness'])
        self.table.setRootIsDecorated(False); root.addWidget(self.table)
        self.status = QLabel('Connecting to the running sensor service…' if self.keys else 'This Face has no sensor bindings.')
        self.status.setWordWrap(True); root.addWidget(self.status)
        buttons = QDialogButtonBox(QDialogButtonBox.StandardButton.Close)
        buttons.rejected.connect(self.reject); root.addWidget(buttons)
        self._executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix='lumi-sensor-status')
        self._future = None; self._discard_reply = False; self._last_submit = float('-inf'); self._closed = False
        self._timer = QTimer(self); self._timer.setInterval(500); self._timer.timeout.connect(self._tick)
        self.finished.connect(self._dispose)
        self._display({'available': False})

    def _read(self):
        return ServiceClient(timeout=2).request('metrics', keys=list(self.keys))

    def _display(self, reply):
        self.table.clear()
        for key, value, freshness, kind in reading_rows(self.keys, reply):
            item = QTreeWidgetItem([key, value, freshness])
            if kind != 'current':item.setForeground(2, QColor('#D99840'))
            self.table.addTopLevelItem(item)
        for column in range(3):self.table.resizeColumnToContents(column)

    def _tick(self):
        if self._closed or not self.keys or not self.isVisible() or self.isMinimized():return
        if self._future is not None:
            if not self._future.done():return
            try:
                reply = self._future.result()
                if not isinstance(reply, dict):raise ValueError('Invalid sensor reply')
                if self._discard_reply:
                    reply = {'available': False}; self._last_submit = float('-inf')
                self._display(reply)
                self.status.setText('Live owner readings. Delayed samples have passed their expected polling interval.' if reply.get('available') else 'Sensor feed unavailable.')
            except (OSError, RuntimeError, ValueError, KeyError, TypeError):
                self._display({'available':False})
                self.status.setText('Sensor service unavailable. The display has not been changed.')
            self._future = None; self._discard_reply = False
        if time.monotonic()-self._last_submit >= 2:
            self._last_submit = time.monotonic()
            self._future = self._executor.submit(self._read)

    def _activity(self):
        if getattr(self, '_closed', True):return
        if self.isVisible() and not self.isMinimized() and self.keys:
            self._timer.start(); self._tick()
        else:
            self._timer.stop()
            if self._future is not None:self._discard_reply = True
            self._display({'available': False})

    def showEvent(self, event):
        super().showEvent(event); self._activity()

    def hideEvent(self, event):
        super().hideEvent(event); self._activity()

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == QEvent.Type.WindowStateChange:self._activity()

    def _dispose(self, *_):
        if self._closed:return
        self._closed = True; self._timer.stop()
        self._executor.shutdown(wait=False, cancel_futures=True)

    def closeEvent(self, event):
        self._dispose(); super().closeEvent(event)
