"""lumi GUI — a PySide6 front-end for the rev C panel driver.

Architecture: a DeviceWorker QObject on a QThread sends local API requests to
one persistent service. Only that service owns the Device. Opening or closing
the GUI leaves playback and overlays running.

Run with:  lumi gui
"""
from __future__ import annotations

from PySide6.QtCore import QObject, QThread, Signal, Slot, Qt, QTimer, QSize, QElapsedTimer, QEvent
from PySide6.QtGui import QPixmap, QIcon, QMovie, QColor, QShortcut, QKeySequence
from pathlib import Path
from datetime import datetime
from typing import NamedTuple


def _find_logo() -> Path:
    """Locate the bundled Lumi.png across editable (src/Lumi.png) and wheel
    (inside the package) layouts. Returns a Path that may not exist."""
    here = Path(__file__).resolve()
    for c in (here.parent.parent / "Lumi.png", here.parent / "Lumi.png"):
        if c.exists():
            return c
    return here.parent.parent / "Lumi.png"  # default; .exists() guards callers


LOGO_PATH = _find_logo()
from PySide6.QtWidgets import (
    QApplication, QMainWindow, QWidget, QFrame, QVBoxLayout, QHBoxLayout, QPushButton,
    QSlider, QLabel, QListWidget, QListWidgetItem, QListView, QFileDialog, QStatusBar, QGroupBox, QMessageBox,
    QComboBox, QAbstractItemView, QProgressDialog, QProgressBar, QGridLayout, QCheckBox,
    QTabWidget, QFormLayout, QSpinBox, QColorDialog, QInputDialog, QLineEdit,
)

from lumi import media as M
from lumi import state
from lumi.log import logger
from lumi.preview import RoundPreview
import logging
import threading
from copy import deepcopy
from contextlib import nullcontext


class _LogSignal(QObject):
    """Marries stdlib logging (worker thread) to a Qt signal (UI thread)."""
    fired = Signal(str)


class GuiLogHandler(logging.Handler):
    def __init__(self, sig: _LogSignal):
        super().__init__()
        self._sig = sig

    def emit(self, record):
        try:
            self._sig.fired.emit(self.format(record))
        except Exception:
            pass


class SensorControls(NamedTuple):
    enabled: QCheckBox
    source: QComboBox
    x: QSpinBox
    y: QSpinBox
    size: QSpinBox
    color: QPushButton
    background: QPushButton
    opacity: QSpinBox
    unit: QComboBox


# --------------------------------------------------------------------------- worker

class DeviceWorker(QObject):
    """Qt adapter for the persistent service. Owns no serial connection."""
    connected = Signal(str)
    log = Signal(str)
    busy = Signal(bool)
    media_list = Signal(list)
    brightness_value = Signal(int)
    capacity_info = Signal(str)
    now_playing = Signal(str)
    preview_request = Signal(str)
    progress = Signal(str, float)
    overlay_applied = Signal()
    face_applying = Signal(int, str)
    face_applied = Signal(int, str, dict)
    face_failed = Signal(int, str, str)
    application_changed = Signal(object, str)

    def __init__(self, size='2.1"'):
        super().__init__()
        from lumi.service import ServiceClient
        self.client = ServiceClient()
        self._attached = False
        self._lib_mode = "video"
        self._status_timer = None
        self._last_status = {}
        self._face_lock = threading.Lock()
        self._pending_face = None
        self._face_scheduled = False

    def _event(self, event, *args):
        if event == "progress":
            self.progress.emit(*args)

    def _request(self, operation, **params):
        from lumi.service import ensure_service
        if not self._attached:
            ensure_service()
            self._attached = True
        try:
            result = self.client.request(operation, callback=self._event, **params)
        except (FileNotFoundError, ConnectionRefusedError):
            # These failures precede acceptance. Never retry a timed-out upload.
            self._attached = False
            ensure_service()
            self._attached = True
            result = self.client.request(operation, callback=self._event, **params)
        if isinstance(result, dict):
            status = result.get("status", result)
            if "state" in status:
                self._sync_status(status)
        return result

    def _sync_status(self, status):
        previous = self._last_status
        if 'last_applied' in status and (status['last_applied'] != previous.get('last_applied') or status.get('activity_error') != previous.get('activity_error')):
            self.application_changed.emit(status['last_applied'], status.get('activity_error', ''))
        if status.get("info") != previous.get("info"):
            self.connected.emit(status["info"])
        if status.get("brightness") != previous.get("brightness"):
            self.brightness_value.emit(status["brightness"])
        if status.get("playing") != previous.get("playing"):
            path = status.get("playing")
            self.now_playing.emit(path.rsplit("/", 1)[-1] if path else "")
            if path:
                self.preview_request.emit(path)
        if status.get("face_id") != previous.get("face_id"):
            self.overlay_applied.emit()
        self._last_status = status

    def _run(self, operation, **params):
        self.busy.emit(True)
        try:
            return self._request(operation, **params)
        except Exception as exc:
            self.log.emit(f"Service: {exc}")
        finally:
            self.busy.emit(False)

    @Slot()
    def connect_dev(self):
        # Initial connection should leave setup and sample previews usable.
        try:
            self._request("connect")
        except Exception as exc:
            self.log.emit(f"Service: {exc}")
        if self._status_timer is None:
            self._status_timer = QTimer(self)
            self._status_timer.setSingleShot(True)
            self._status_timer.timeout.connect(self._poll_status)
        self._status_timer.start(5000)

    @Slot()
    def _poll_status(self):
        try:
            self._request("status")
        except Exception as exc:
            self.log.emit(f"Service status: {exc}")
        finally:
            self._status_timer.start(5000)

    @Slot(int)
    def set_brightness(self, level):
        self._run("brightness", level=level)

    @Slot(str)
    def show_image_path(self, path):
        self._run("show_image", path=str(Path(path).resolve()))

    @Slot(str)
    def apply_positioned(self, src_path):
        geom = getattr(self, "_geom", None)
        if not geom:
            self.log.emit("No geometry; load media first.")
            return
        rotate = getattr(self, "_rotate", 0)
        self.busy.emit(True)
        try:
            self.progress.emit("Rendering…", -1.0)
            with M.prepared_positioned(src_path, geom, rotate) as (output, mode):
                self._request("upload", path=str(output), mode=mode)
            self.refresh_media()
        except Exception as exc:
            self.log.emit(f"Apply failed: {exc}")
        finally:
            self.busy.emit(False)

    @Slot(str)
    def upload_media(self, path):
        mode = "image" if Path(path).suffix.lower() in (".png", ".jpg", ".jpeg", ".bmp") else "video"
        self.busy.emit(True)
        try:
            prepared = nullcontext(Path(path))
            if mode == "video":
                self.progress.emit("Transcoding…", -1.0)
                prepared = M.prepared_video(path)
            with prepared as output:
                result = self._request("upload", path=str(Path(output).resolve()), mode=mode)
            if result:
                self.refresh_media()
        except Exception as exc:
            self.log.emit(f"Upload failed: {exc}")
        finally:
            self.busy.emit(False)

    @Slot(str)
    def play(self, name):
        self._run("play", name=name, mode=self._lib_mode)

    @Slot()
    def delete_files(self):
        self._run("delete", names=getattr(self, "_del_names", []), mode=self._lib_mode, resume=True)
        self.refresh_media()

    @Slot()
    def screen_on(self):
        self._run("screen_on")

    @Slot()
    def screen_off(self):
        self._run("screen_off")

    @Slot()
    def power_off(self):
        self._run("power_off")

    @Slot()
    def refresh_media(self):
        result = self._run("library", mode=self._lib_mode)
        if result:
            self.media_list.emit(result["files"])
            self._show_capacity(result["capacity"])

    def _show_capacity(self, stores):
        if stores:
            store = max(stores, key=lambda item: item["total_kb"])
            used, total, free = (store[key] / 1024 for key in ("used_kb", "total_kb", "free_kb"))
            percent = used / total * 100 if total else 0
            self.capacity_info.emit(f"{used:.0f} / {total:.0f} MB used  ({free:.0f} MB free · {percent:.0f}% used)")

    @Slot()
    def refresh_capacity(self):
        self._show_capacity(self._run("capacity"))

    @Slot(bool)
    def set_overlay_enabled(self, enabled):
        self._run("configure_overlay", enabled=enabled)

    @Slot()
    def apply_overlay(self):
        result = self._run("configure_overlay", enabled=True)
        if result and result["state"] == "ready":
            self.overlay_applied.emit()
        elif result:
            self.log.emit("Overlay settings saved; waiting for the panel.")

    def queue_face(self, token, face_id, options):
        """Thread-safe handoff; overwrite choices not yet sent to the service."""
        from PySide6.QtCore import QMetaObject
        with self._face_lock:
            self._pending_face = (token, face_id, deepcopy(options))
            schedule = not self._face_scheduled
            self._face_scheduled = True
        if schedule:
            QMetaObject.invokeMethod(self, "apply_next_face", Qt.ConnectionType.QueuedConnection)

    def cancel_pending_faces(self):
        with self._face_lock:
            self._pending_face = None

    @Slot()
    def apply_next_face(self):
        from PySide6.QtCore import QMetaObject
        with self._face_lock:
            request = self._pending_face
            self._pending_face = None
            if request is None:
                self._face_scheduled = False
                return
        token, face_id, options = request
        self.face_applying.emit(token, face_id)
        try:
            result = self._request("apply_face", face_id=face_id, options=options)
            self.face_applied.emit(token, face_id, result)
        except Exception as exc:
            self.face_failed.emit(token, face_id, str(exc))
        finally:
            with self._face_lock:
                again = self._pending_face is not None
                if not again:
                    self._face_scheduled = False
            if again:
                QMetaObject.invokeMethod(self, "apply_next_face", Qt.ConnectionType.QueuedConnection)

    @Slot()
    def release_panel(self):
        """Detach the UI. No service shutdown, power-off, or device operations."""
        if self._status_timer:
            self._status_timer.stop()
        self.cancel_pending_faces()


# --------------------------------------------------------------------------- preview file dialog

class PreviewFileDialog(QFileDialog):
    """QFileDialog with a live preview sidebar.

    Adds a QLabel to the dialog's grid layout (right-hand sidebar) and updates
    it as the user navigates via `currentChanged` -- images, animated GIFs, and
    the first frame of a video. No reparenting of internal widgets, so the
    native dialog layout stays intact.
    """

    def __init__(self, parent=None, caption="", directory="", filter=""):
        super().__init__(parent, caption, directory, filter)
        self.setOption(QFileDialog.Option.DontUseNativeDialog, True)
        self._movie = None
        self._last_path = ""

        self._pv = QLabel("Select a file to preview")
        self._pv.setMinimumSize(300, 300)
        self._pv.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self._pv.setWordWrap(True)
        self._pv.setStyleSheet(
            "QLabel{background:#1c1c24;border:1px solid #2e2e38;border-radius:10px;color:#8a8a96;}"
        )

        # Slot the preview into the dialog grid as a right-hand sidebar spanning
        # all rows (new column at the end -- does not disturb existing layout).
        lay = self.layout()
        if isinstance(lay, QGridLayout):
            col = lay.columnCount()
            rows = lay.rowCount()
            lay.addWidget(self._pv, 0, col, rows, 1)
            lay.setColumnStretch(col, 1)
        self.resize(self.size().width() + 340, max(self.size().height(), 600))

        self.currentChanged.connect(self._on_current_changed)

    # -- preview update -----------------------------------------------------

    def _on_current_changed(self, path):
        if path == self._last_path:
            return
        self._last_path = path
        self._stop_anim()
        p = Path(path)
        if not p.is_file():
            self._set_text("Select a file to preview")
            return
        ext = p.suffix.lower()
        if ext in (".png", ".jpg", ".jpeg", ".bmp"):
            self._show_pixmap(QPixmap(path))
        elif ext == ".gif":
            self._show_gif(path)
        elif ext in (".mp4", ".mov", ".avi", ".mkv", ".webm"):
            self._show_video_frame(path)
        else:
            self._set_text("No preview for " + ext[1:].upper())

    def _show_pixmap(self, pm):
        if pm.isNull():
            self._set_text("Failed to load image")
            return
        self._pv.setPixmap(pm.scaled(
            self._pv.size(), Qt.AspectRatioMode.KeepAspectRatio,
            Qt.TransformationMode.SmoothTransformation))

    def _show_gif(self, path):
        m = QMovie(path, parent=self)
        if not m.isValid():
            self._set_text("Failed to load GIF")
            return
        self._movie = m
        m.setScaledSize(self._pv.size())
        self._pv.setMovie(m)
        m.start()

    def _show_video_frame(self, path):
        import subprocess, tempfile, os
        tmp = tempfile.NamedTemporaryFile(suffix=".png", delete=False).name
        try:
            for seek in (["-ss", "0.3"], []):
                r = subprocess.run(
                    ["ffmpeg", "-y"] + seek + ["-i", path, "-frames:v", "1", "-an",
                     "-vf", "scale=320:-2:flags=lanczos", tmp],
                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                    check=False, timeout=8)
                if r.returncode == 0 and os.path.exists(tmp) and os.path.getsize(tmp) > 0:
                    break
            self._show_pixmap(QPixmap(tmp))
        except Exception:
            self._set_text("Video (no preview)")
        finally:
            if os.path.exists(tmp):
                try:
                    os.unlink(tmp)
                except OSError:
                    pass

    # -- helpers ------------------------------------------------------------

    def _set_text(self, text):
        self._pv.setMovie(None)
        self._pv.clear()
        self._pv.setText(text)

    def _stop_anim(self):
        if self._movie is not None:
            self._movie.stop()
            self._movie = None
        self._pv.setMovie(None)
# --------------------------------------------------------------------------- window

class MainWindow(QMainWindow):
    def __init__(self):
        super().__init__()
        from lumi import overlay, gui_settings
        overlay.load_config()  # Reject newer schemas before creating a worker thread.
        self._setup_seen = gui_settings.setup_seen()
        self.setWindowTitle("Lumi — LCD Panel")
        self.resize(560, 560)

        # --- worker thread -------------------------------------------------
        self.thread = QThread()
        self.worker = DeviceWorker(size='2.1"')
        self.worker.moveToThread(self.thread)
        self.thread.finished.connect(self.worker.deleteLater)
        # wire worker signals -> UI
        self.worker.log.connect(self._log)
        self.worker.busy.connect(self._set_busy)
        self.worker.connected.connect(self._on_connected)
        self.worker.media_list.connect(self._on_media)
        self.worker.brightness_value.connect(self._on_brightness_value)
        self.worker.capacity_info.connect(self._on_capacity)
        self.worker.now_playing.connect(self._on_now_playing)
        self.worker.preview_request.connect(self._on_preview_request)
        self.worker.progress.connect(self._on_progress)
        self.worker.overlay_applied.connect(self._on_overlay_applied)
        self.worker.face_applying.connect(self._on_face_applying)
        self.worker.face_applied.connect(self._on_face_applied)
        self.worker.face_failed.connect(self._on_face_failed)
        self.worker.application_changed.connect(self._on_last_application)
        self._prog: QProgressDialog | None = None

        # Bridge the lumi library logger into the GUI log panel (thread-safe).
        self._log_sig = _LogSignal()
        self._log_sig.fired.connect(self._log)
        self._log_handler = GuiLogHandler(self._log_sig)
        self._log_handler.setFormatter(logging.Formatter("%(message)s"))
        logging.getLogger("lumi").addHandler(self._log_handler)

        self._build_ui()
        self.thread.start()
        # Attach to the service without transferring device ownership.
        # Auto-connect on start (runs connect_dev on the worker thread)
        from PySide6.QtCore import QMetaObject, Qt
        QMetaObject.invokeMethod(self.worker, "connect_dev", Qt.ConnectionType.QueuedConnection)

    # --- UI ----------------------------------------------------------------

    def _build_ui(self):
        root = QWidget()
        page = QVBoxLayout(root)
        page.setContentsMargins(18, 18, 18, 12)
        page.setSpacing(12)

        # ---- Header -------------------------------------------------------
        header = QHBoxLayout()
        if LOGO_PATH.exists():
            logo = QLabel()
            pm = QPixmap(str(LOGO_PATH))
            if not pm.isNull():
                # Logo includes the "Lumi" wordmark, so it stands in for the title.
                logo.setPixmap(pm.scaledToHeight(40, Qt.TransformationMode.SmoothTransformation))
                header.addWidget(logo)
        self.status_label = QLabel("Not connected"); self.status_label.setObjectName("dim")
        header.addStretch(1); header.addWidget(self.status_label)
        page.addLayout(header)

        outer = QHBoxLayout()
        outer.setSpacing(12)
        page.addLayout(outer, 1)

        # ---- Left card: round preview + load/apply -----------------------
        left = QVBoxLayout()
        left.setContentsMargins(16, 16, 16, 16); left.setSpacing(12)
        # Header: "Preview" title left, rotate control top-right
        top = QHBoxLayout()
        lh = QLabel("Preview"); lh.setObjectName("h2")
        self.rotate = QComboBox()
        self.rotate.addItems(["0", "90", "180", "270"])
        self.rotate.setCurrentText("0")
        self.rotate.setToolTip("Degrees clockwise to rotate media when applying to the panel")
        rl = QLabel("Rotate:"); rl.setObjectName("dim")
        top.addWidget(lh); top.addStretch(1); top.addWidget(rl); top.addWidget(self.rotate)
        left.addLayout(top)
        self.preview = RoundPreview(size=330)
        left.addWidget(self.preview, alignment=Qt.AlignmentFlag.AlignCenter)
        self.now_label = QLabel("Nothing playing"); self.now_label.setObjectName("dim")
        self.now_label.setAlignment(Qt.AlignmentFlag.AlignCenter)
        left.addWidget(self.now_label)
        row = QHBoxLayout()
        b_load = QPushButton("Load Media…"); b_load.clicked.connect(self._load_media)
        b_apply = QPushButton("Apply Media to Panel"); b_apply.setObjectName("primary")
        b_apply.clicked.connect(self._apply)
        b_reset = QPushButton("Reset Fit"); b_reset.clicked.connect(self.preview._reset_transform_to_fit)
        row.addWidget(b_load); row.addWidget(b_apply, 1); row.addWidget(b_reset)
        left.addLayout(row)
        hint = QLabel("Drag to pan · scroll to zoom inside the round display.")
        hint.setObjectName("dim"); hint.setWordWrap(True)
        left.addWidget(hint)
        outer.addWidget(self._card(left), 1)

        # ---- Right card: controls + library ------------------------------
        right = QVBoxLayout()
        right.setContentsMargins(16, 16, 16, 16); right.setSpacing(10)

        gb = QGroupBox("Brightness")
        h = QHBoxLayout(gb)
        self.slider = QSlider(Qt.Orientation.Horizontal); self.slider.setRange(0, 100); self.slider.setValue(50)
        self.slider.valueChanged.connect(lambda v: self.bright_val.setText(f"{v}%"))
        self.slider.sliderReleased.connect(lambda: self._invoke("set_brightness", self.slider.value()))
        self.bright_val = QLabel("50%"); self.bright_val.setMinimumWidth(40)
        h.addWidget(self.slider, 1); h.addWidget(self.bright_val)
        right.addWidget(gb)

        row2 = QHBoxLayout()
        b_on = QPushButton("Screen On"); b_on.clicked.connect(lambda: self._call("screen_on"))
        b_off = QPushButton("Screen Off"); b_off.clicked.connect(lambda: self._call("screen_off"))
        b_pwr = QPushButton("Power Off"); b_pwr.setObjectName("danger")
        b_pwr.clicked.connect(self._power_off)
        row2.addWidget(b_on); row2.addWidget(b_off); row2.addWidget(b_pwr)
        right.addLayout(row2)

        lib_row = QHBoxLayout()
        lib_label = QLabel("Library"); lib_label.setObjectName("h2")
        self.lib_mode = QComboBox()
        self.lib_mode.addItems(["Videos", "Images"])
        self.lib_mode.currentIndexChanged.connect(lambda: self._on_lib_mode())
        lib_row.addWidget(lib_label); lib_row.addStretch(1); lib_row.addWidget(self.lib_mode)
        right.addLayout(lib_row)
        self.usage_label = QLabel("Storage: …"); self.usage_label.setObjectName("dim")
        right.addWidget(self.usage_label)
        self.media = QListWidget()
        self.media.setSelectionMode(QAbstractItemView.SelectionMode.ExtendedSelection)
        self.media.setToolTip(
            "Device directory listings are capped at 512 bytes (~15–18 entries).\n"
            "Files beyond that are hidden but still stored on the flash.\n\n"
            "• Deleting files frees space in this window, so previously-hidden\n"
            "  files surface as you remove others.\n"
            "• Files you upload are remembered locally and always shown here,\n"
            "  even when the device hides them.\n"
            "• Delete works on any known name (hidden or not)."
        )
        right.addWidget(self.media, 1)
        row3 = QHBoxLayout()
        b_refresh = QPushButton("Refresh list"); b_refresh.clicked.connect(self._refresh)
        b_play = QPushButton("Play"); b_play.setObjectName("primary")
        b_play.clicked.connect(self._play_selected)
        b_del = QPushButton("Delete"); b_del.setObjectName("danger")
        b_del.clicked.connect(self._delete)
        row3.addWidget(b_refresh); row3.addWidget(b_play, 1); row3.addWidget(b_del)
        right.addLayout(row3)
        outer.addWidget(self._card(right), 1)

        # ---- Log card (bottom) -------------------------------------------
        logc = QVBoxLayout(); logc.setContentsMargins(16, 12, 16, 12); logc.setSpacing(6)
        ll = QLabel("Log"); ll.setObjectName("h2"); logc.addWidget(ll)
        self.logw = QListWidget(); self.logw.setObjectName("log"); self.logw.setMaximumHeight(110)
        logc.addWidget(self.logw)
        page.addWidget(self._card(logc))

        # ---- Tabs --------------------------------------------------------
        self.tabs = QTabWidget()
        self.face_page = self._build_faces_page()
        self.media_page = root
        self.overlay_page = self._build_overlay_page()
        self.tabs.addTab(self.face_page, "Faces")
        self.tabs.addTab(self.media_page, "Media")
        self.tabs.addTab(self.overlay_page, "Overlay")
        from lumi.setup_ui import SetupPage
        self.setup_page = SetupPage()
        self.setup_page.open_faces.connect(lambda: self.tabs.setCurrentWidget(self.face_page))
        self.setup_page.reconnect.connect(lambda: self._call("connect_dev"))
        self.tabs.addTab(self.setup_page, "Setup")
        if not self._setup_seen:
            self.tabs.setCurrentWidget(self.setup_page)
        self.tabs.currentChanged.connect(self._on_tab_changed)
        self.setCentralWidget(self.tabs)

        self.setStatusBar(QStatusBar())
        self._loaded_path: str | None = None
        self._on_tab_changed()
        self.resize(940, 660)

    @staticmethod
    def _card(layout: QVBoxLayout) -> QFrame:
        f = QFrame(); f.setObjectName("card")
        layout.setContentsMargins(16, 16, 16, 16)
        f.setLayout(layout)
        return f

    # --- Overlay settings page --------------------------------------------

    def _build_faces_page(self):
        page = QWidget()
        layout = QVBoxLayout(page)
        layout.setContentsMargins(18, 18, 18, 12)
        title = QLabel("Choose a face"); title.setObjectName("h2")
        layout.addWidget(title)
        hint = QLabel("Click a face to apply it over your current media. Preview changes are immediate; panel transfers take a few seconds.")
        hint.setWordWrap(True)
        layout.addWidget(hint)
        feedback = QFrame(); feedback.setObjectName("card")
        feedback_layout = QVBoxLayout(feedback)
        feedback_layout.setContentsMargins(12, 10, 12, 10)
        feedback_row = QHBoxLayout()
        self.face_status = QLabel("Choose a face. Your media keeps playing underneath.")
        self.face_status.setTextFormat(Qt.TextFormat.PlainText)
        self.face_status.setWordWrap(True)
        self.face_status.setAccessibleName("Face application status")
        feedback_row.addWidget(self.face_status, 1)
        self.face_elapsed = QLabel(); self.face_elapsed.setObjectName("dim")
        self.face_elapsed.hide(); feedback_row.addWidget(self.face_elapsed)
        self.face_retry = QPushButton("Retry")
        self.face_retry.setToolTip("Retry the last failed Face with the same settings.")
        self.face_retry.clicked.connect(self._retry_face)
        self.face_retry.hide(); feedback_row.addWidget(self.face_retry)
        feedback_layout.addLayout(feedback_row)
        self.face_progress = QProgressBar()
        self.face_progress.setRange(0, 0)
        self.face_progress.setTextVisible(False)
        self.face_progress.setAccessibleName("Applying Face")
        self.face_progress.setStyleSheet("QProgressBar { border: 0; background: #30303C; border-radius: 3px; max-height: 6px; } QProgressBar::chunk { background: #D55BFF; border-radius: 3px; }")
        self.face_progress.hide(); feedback_layout.addWidget(self.face_progress)
        self.face_last_applied = QLabel('Last applied: not recorded yet')
        self.face_last_applied.setObjectName('dim')
        self.face_last_applied.setTextFormat(Qt.TextFormat.PlainText)
        self.face_last_applied.setWordWrap(True)
        feedback_layout.addWidget(self.face_last_applied)
        try:
            self._on_last_application(state.load_application())
        except (OSError, ValueError):
            self.face_last_applied.setText('Last applied: history unavailable')
        self._face_clock = QElapsedTimer()
        self._face_feedback_timer = QTimer(self)
        self._face_feedback_timer.setInterval(1000)
        self._face_feedback_timer.timeout.connect(self._update_face_elapsed)
        layout.addWidget(feedback)
        filters = QHBoxLayout()
        self.face_search = QLineEdit()
        self.face_search.setPlaceholderText('Search faces by name or description…')
        self.face_search.setAccessibleName('Search faces')
        self.face_search.setClearButtonEnabled(True)
        self.face_filter = QComboBox()
        self.face_filter.setAccessibleName('Filter faces')
        for label, value in [('All faces', 'all'), ('Built-in', 'builtin'), ('My faces', 'user'),
                             ('Clocks only', 'clock'), ('Performance', 'performance')]:
            self.face_filter.addItem(label, value)
        self.face_favorites_only = QCheckBox('Favorites')
        self.face_tag_filter = QComboBox(); self.face_tag_filter.setAccessibleName('Filter Face tags')
        self.face_tag_filter.addItem('All tags', '')
        filters.addWidget(self.face_search, 1); filters.addWidget(self.face_filter)
        filters.addWidget(self.face_favorites_only); filters.addWidget(self.face_tag_filter)
        layout.addLayout(filters)
        self.face_matches = QLabel()
        self.face_matches.setObjectName('dim')
        self.face_matches.setTextFormat(Qt.TextFormat.PlainText)
        layout.addWidget(self.face_matches)
        shortcut = QShortcut(QKeySequence('Ctrl+F'), page)
        shortcut.setContext(Qt.ShortcutContext.WidgetWithChildrenShortcut)
        shortcut.activated.connect(self.face_search.setFocus)
        row = QHBoxLayout()
        self.face_list = QListWidget()
        self.face_list.setViewMode(QListView.ViewMode.IconMode)
        self.face_list.setMovement(QListView.Movement.Static)
        self.face_list.setResizeMode(QListView.ResizeMode.Adjust)
        self.face_list.setIconSize(QSize(144, 144))
        self.face_list.setGridSize(QSize(184, 190))
        self.face_list.setSpacing(8)
        self.face_list.setWordWrap(True)
        self.face_list.setMinimumWidth(390)
        row.addWidget(self.face_list, 1)
        details = QVBoxLayout()
        self.face_preview = QLabel()
        self.face_preview.setFixedSize(230, 230)
        self.face_preview.setAlignment(Qt.AlignmentFlag.AlignCenter)
        details.addWidget(self.face_preview)
        self.face_name = QLabel(); self.face_name.setObjectName("h2")
        self.face_description = QLabel(); self.face_description.setWordWrap(True)
        self.face_credit = QLabel(); self.face_credit.setWordWrap(True); self.face_credit.setObjectName("dim")
        for label in (self.face_name, self.face_description, self.face_credit):
            label.setTextFormat(Qt.TextFormat.PlainText)
            details.addWidget(label)
        organization = QHBoxLayout()
        self.face_favorite = QPushButton('☆ Favorite'); self.face_favorite.setCheckable(True)
        self.face_favorite.setAccessibleName('Favorite selected Face')
        self.face_favorite.toggled.connect(self._toggle_face_favorite)
        self.face_tags = QPushButton('Tags…'); self.face_tags.clicked.connect(self._edit_face_tags)
        organization.addWidget(self.face_favorite); organization.addWidget(self.face_tags)
        details.addLayout(organization)
        self.face_organization_status = QLabel(); self.face_organization_status.setWordWrap(True)
        self.face_organization_status.setTextFormat(Qt.TextFormat.PlainText); self.face_organization_status.hide()
        details.addWidget(self.face_organization_status)
        sample = QLabel("Sample readings · 480 × 480 round panel")
        sample.setObjectName("dim")
        details.addWidget(sample)
        form = QFormLayout()
        self.face_accent = QPushButton("#6FD8FF")
        self.face_unit = QComboBox(); self.face_unit.addItems(["MHz", "GHz"])
        form.addRow("Accent", self.face_accent)
        form.addRow("CPU frequency", self.face_unit)
        self.face_time = QComboBox()
        self.face_time.addItem("24-hour · 14:35", "24h")
        self.face_time.addItem("12-hour · 2:35 PM", "12h")
        form.addRow("Time format", self.face_time)
        self.face_interval = QSpinBox(); self.face_interval.setRange(1, 60)
        self.face_interval.setSpecialValueText('Face default')
        self.face_interval.setSuffix(' s')
        self.face_interval.setToolTip('Delay after a completed frame; USB transfer time is additional. Clocks still follow visible time boundaries.')
        form.addRow('Refresh delay', self.face_interval)
        self.face_font = QPushButton("Face default")
        self.face_font.clicked.connect(self._choose_face_font)
        form.addRow("Default font", self.face_font)
        self.face_sensor_status = QPushButton('Live sensor status…')
        self.face_sensor_status.clicked.connect(self._show_face_sensor_status)
        form.addRow('Readings', self.face_sensor_status)
        self.face_background = QPushButton("Customize…")
        self.face_background.clicked.connect(self._choose_face_background)
        form.addRow("Background", self.face_background)
        details.addLayout(form)
        details.addStretch(1)
        row.addLayout(details)
        layout.addLayout(row, 1)
        actions = QHBoxLayout()
        import_button = QPushButton("Import face…")
        export_button = QPushButton("Export selected face…")
        refresh_button = QPushButton("Refresh gallery")
        duplicate_button = QPushButton("Duplicate…")
        community_button = QPushButton("Community faces…")
        community_button.clicked.connect(self._community_faces)
        edit_button = QPushButton("Edit face…")
        edit_button.clicked.connect(self._edit_face)
        import_button.clicked.connect(self._import_face)
        export_button.clicked.connect(self._export_face)
        refresh_button.clicked.connect(lambda: self._reload_faces())
        duplicate_button.clicked.connect(self._duplicate_face)
        actions.addWidget(import_button); actions.addWidget(export_button); actions.addWidget(duplicate_button)
        actions.addStretch(1); actions.addWidget(refresh_button)
        layout.addLayout(actions)
        defaults = QHBoxLayout()
        reset = QPushButton("Reset selected styling")
        restore = QPushButton("Restore default face")
        reset.clicked.connect(self._reset_face_options)
        restore.clicked.connect(self._restore_default_face)
        defaults.addWidget(edit_button); defaults.addWidget(community_button)
        defaults.addWidget(reset); defaults.addWidget(restore); defaults.addStretch(1)
        layout.addLayout(defaults)
        self._face_generation = 0
        self._face_waiting = False
        self._face_selected = None
        self._face_options = {}
        self.face_list.currentItemChanged.connect(lambda item, previous: self._show_face(item))
        self.face_list.itemClicked.connect(lambda item: self._submit_face())
        self.face_list.itemActivated.connect(lambda item: self._submit_face())
        self.face_accent.clicked.connect(self._choose_face_accent)
        self.face_unit.currentIndexChanged.connect(self._face_options_changed)
        self.face_time.currentIndexChanged.connect(self._face_time_changed)
        self.face_interval.valueChanged.connect(self._face_interval_changed)
        self.face_favorites_only.toggled.connect(self._filter_faces)
        self.face_tag_filter.currentIndexChanged.connect(self._filter_faces)
        self.face_search.textChanged.connect(self._filter_faces)
        self.face_filter.currentIndexChanged.connect(self._filter_faces)
        self.face_search.returnPressed.connect(self._focus_face_results)
        self.face_list.setToolTip('Click a Face or press Enter to apply. Arrow keys browse previews.')
        self._reload_faces()
        return page

    @staticmethod
    def _face_pixmap(definition, options, size):
        from PIL import ImageQt
        from lumi import faces
        return QPixmap.fromImage(ImageQt.ImageQt(faces.preview(definition, options, size)))

    def _reload_faces(self, select=None):
        from lumi import faces, overlay
        from lumi.face_design import expand
        from lumi import gallery_preferences
        self._face_catalog, errors = faces.catalog()
        try:
            self._gallery_preferences = gallery_preferences.load()
        except (OSError, ValueError) as exc:
            self._gallery_preferences = {'favorites':[], 'tags':{}}
            errors.append(f'Gallery organization unavailable: {exc}')
        self._refresh_face_tag_choices()
        cfg = overlay.load_config()
        self._saved_face_options = cfg.get("face_options", {})
        if not isinstance(self._saved_face_options, dict):
            self._saved_face_options = {}
        if select is not None:
            self.face_search.blockSignals(True); self.face_search.clear(); self.face_search.blockSignals(False)
            self.face_filter.blockSignals(True); self.face_filter.setCurrentIndex(0); self.face_filter.blockSignals(False)
            self.face_favorites_only.blockSignals(True); self.face_favorites_only.setChecked(False); self.face_favorites_only.blockSignals(False)
            self.face_tag_filter.blockSignals(True); self.face_tag_filter.setCurrentIndex(0); self.face_tag_filter.blockSignals(False)
        select = select or self._face_selected or cfg.get("face", {}).get("id")
        self.face_list.blockSignals(True)
        self.face_list.clear()
        selected_row = 0
        for face_id, definition in self._face_catalog.items():
            try:
                options = faces.normalize_options(definition, self._saved_face_options.get(face_id))
            except faces.FaceError:
                options = faces.normalize_options(definition)
            try:
                pixmap = self._face_pixmap(definition, options, 144)
            except (OSError, ValueError) as exc:
                errors.append(f"{definition['name']}: {exc}")
                continue
            item = QListWidgetItem(QIcon(pixmap), definition["name"])
            item.setData(Qt.ItemDataRole.UserRole, face_id)
            roles = {widget.get('data', '') for widget in expand(definition)}
            performance = any(role.startswith(('cpu.', 'gpu.', 'mem.')) for role in roles)
            categories = {face_id.split(':', 1)[0]}
            if performance:categories.add('performance')
            elif any(role.startswith('clock.') for role in roles):categories.add('clock')
            item.setData(Qt.ItemDataRole.UserRole + 1,
                         ' '.join((definition['name'], definition.get('description', ''), definition.get('author', ''))).casefold())
            item.setData(Qt.ItemDataRole.UserRole + 2, sorted(categories))
            item.setToolTip(definition.get('description', ''))
            self._organize_face_item(item)
            self.face_list.addItem(item)
            if face_id == select:
                selected_row = self.face_list.count() - 1
        self.face_list.setCurrentRow(selected_row)
        self.face_list.blockSignals(False)
        self._filter_faces(refresh=True)
        if errors:
            self.face_status.setText("Some faces could not be loaded: " + "; ".join(errors))

    def _filter_faces(self, *_, refresh=False):
        terms = self.face_search.text().casefold().split()
        category = self.face_filter.currentData()
        self.face_list.blockSignals(True)
        visible = []
        for row in range(self.face_list.count()):
            item = self.face_list.item(row)
            face_id = item.data(Qt.ItemDataRole.UserRole)
            organization_match = ((not self.face_favorites_only.isChecked() or face_id in self._gallery_preferences['favorites'])
                                  and (not self.face_tag_filter.currentData() or self.face_tag_filter.currentData() in self._gallery_preferences['tags'].get(face_id, [])))
            matches = organization_match and (category == 'all' or category in item.data(Qt.ItemDataRole.UserRole + 2)) and all(
                term in item.data(Qt.ItemDataRole.UserRole + 1) for term in terms)
            item.setHidden(not matches)
            if matches:visible.append(item)
        current = self.face_list.currentItem()
        if current is None or current.isHidden():
            self.face_list.setCurrentItem(visible[0] if visible else None)
        self.face_list.blockSignals(False)
        chosen = self.face_list.currentItem()
        if refresh or (chosen.data(Qt.ItemDataRole.UserRole) if chosen else None) != self._face_selected:
            self._show_face(chosen)
        self.face_matches.setText(f'{len(visible)} of {self.face_list.count()} faces' if visible else
                                 'No matching faces. Clear search or choose another filter.')

    def _refresh_face_tag_choices(self):
        current = self.face_tag_filter.currentData()
        choices = sorted({tag for key, tags in self._gallery_preferences['tags'].items() if key in self._face_catalog for tag in tags})
        self.face_tag_filter.blockSignals(True); self.face_tag_filter.clear(); self.face_tag_filter.addItem('All tags', '')
        for tag in choices:self.face_tag_filter.addItem(tag, tag)
        self.face_tag_filter.setCurrentIndex(max(0, self.face_tag_filter.findData(current)))
        self.face_tag_filter.blockSignals(False)

    def _organize_face_item(self, item):
        face_id = item.data(Qt.ItemDataRole.UserRole); definition = self._face_catalog[face_id]
        tags = self._gallery_preferences['tags'].get(face_id, [])
        favorite = face_id in self._gallery_preferences['favorites']
        item.setText(('★ ' if favorite else '')+definition['name'])
        item.setData(Qt.ItemDataRole.UserRole + 1, ' '.join((definition['name'], definition.get('description',''), definition.get('author',''), *tags)).casefold())
        item.setToolTip(definition.get('description','')+('\nTags: '+', '.join(tags) if tags else ''))

    def _show_face_organization(self, face_id):
        self.face_favorite.setEnabled(True); self.face_tags.setEnabled(True)
        self.face_favorite.blockSignals(True)
        favorite = face_id in self._gallery_preferences['favorites']
        self.face_favorite.setChecked(favorite); self.face_favorite.setText('★ Favorite' if favorite else '☆ Favorite')
        self.face_favorite.blockSignals(False)
        tags = self._gallery_preferences['tags'].get(face_id, [])
        self.face_tags.setText('Tags…' if not tags else ('Tags: '+', '.join(tags))[:32])
        self.face_tags.setToolTip(', '.join(tags) or 'Organize this Face with local tags')

    def _organization_changed(self):
        self.face_organization_status.clear(); self.face_organization_status.hide()
        for row in range(self.face_list.count()):self._organize_face_item(self.face_list.item(row))
        self._refresh_face_tag_choices(); self._filter_faces()
        if self._face_selected:self._show_face_organization(self._face_selected)

    def _toggle_face_favorite(self, checked):
        if not self._face_selected:return
        from lumi import gallery_preferences
        try:
            self._gallery_preferences = gallery_preferences.set_favorite(self._face_selected, checked)
            self._organization_changed()
        except (OSError, ValueError) as exc:
            self._show_face_organization(self._face_selected)
            self.face_organization_status.setText(f'Favorite could not be saved: {exc}'); self.face_organization_status.show()

    def _edit_face_tags(self):
        if not self._face_selected:return
        from lumi import gallery_preferences
        current = self._gallery_preferences['tags'].get(self._face_selected, [])
        text, accepted = QInputDialog.getText(self, 'Face tags', 'Up to eight tags, separated by commas (24 characters each)', text=', '.join(current))
        if not accepted:return
        try:
            self._gallery_preferences = gallery_preferences.set_tags(self._face_selected, text.split(','))
            self._organization_changed()
        except (OSError, ValueError) as exc:
            self.face_organization_status.setText(f'Tags could not be saved: {exc}'); self.face_organization_status.show()

    def _focus_face_results(self):
        if self.face_list.currentItem() is not None:
            self.face_list.setFocus()
            self.face_list.scrollToItem(self.face_list.currentItem())

    def _show_face_sensor_status(self):
        if not self._face_selected:
            return
        from lumi import faces
        from lumi.sensor_status_ui import SensorStatusDialog
        try:
            layout = faces.compile_layout(self._face_catalog[self._face_selected], self._face_options)
            dialog = SensorStatusDialog(layout.keys, self)
            try:
                dialog.exec()
            finally:
                dialog._dispose(); dialog.deleteLater()
        except (OSError, ValueError) as exc:
            self.face_status.setText(f'Live readings unavailable: {exc}')

    def _community_faces(self):
        from lumi.community_ui import CommunityBrowser
        browser = CommunityBrowser(self)
        browser.imported.connect(self._editor_saved)
        browser.exec()

    def _edit_face(self):
        if not self._face_selected:
            return
        from lumi.face_editor_ui import FaceEditor
        editor = FaceEditor(self._face_catalog[self._face_selected], self._face_options, self, face_id=self._face_selected)
        editor.saved.connect(self._editor_saved)
        editor.exec()

    def _editor_saved(self, face_id, apply):
        from lumi import overlay
        preference_error = None
        try:
            overlay.forget_face_options(face_id)
        except (OSError, ValueError) as exc:
            preference_error = exc
        self._reload_faces(select=face_id)
        from lumi import faces
        if face_id not in self._face_catalog:
            self.face_status.setText("The saved Face is unavailable. Refresh the gallery before applying.")
            return
        self._saved_face_options[face_id] = faces.normalize_options(self._face_catalog[face_id])
        self._show_face(self.face_list.currentItem())
        if apply:
            self._submit_face()
        elif preference_error:
            self.face_status.setText(f"Face saved. Previous styling preferences could not be cleared: {preference_error}")
        else:
            self.face_status.setText("Face saved. Click it to apply your changes.")

    def _show_face(self, item):
        from lumi import faces
        self.face_organization_status.clear(); self.face_organization_status.hide()
        if item is None:
            self._face_selected = None
            self.face_preview.clear(); self.face_name.setText('No matching face')
            self.face_description.clear(); self.face_credit.clear()
            self.face_favorite.setEnabled(False); self.face_tags.setEnabled(False)
            return
        face_id = item.data(Qt.ItemDataRole.UserRole)
        definition = self._face_catalog[face_id]
        self._face_selected = face_id
        try:
            self._face_options = faces.normalize_options(definition, self._saved_face_options.get(face_id))
        except faces.FaceError:
            self._face_options = faces.normalize_options(definition)
        self._show_face_organization(face_id)
        self.face_name.setText(definition["name"])
        self.face_description.setText(definition.get("description", ""))
        self.face_credit.setText(f"{definition['author']} · {definition['license']}")
        self.face_unit.blockSignals(True)
        self.face_unit.setCurrentText(self._face_options["frequency_unit"])
        self.face_unit.setEnabled(any(widget.get("data") == "cpu.freq" for widget in definition["layout"]["widgets"]))
        self.face_unit.blockSignals(False)
        from lumi.face_design import expand
        self.face_time.blockSignals(True)
        self.face_time.setCurrentIndex(self.face_time.findData(self._face_options.get("time_format", "24h")))
        self.face_time.setEnabled(any(widget.get("data") == "clock.time" for widget in expand(definition)))
        self.face_time.blockSignals(False)
        self.face_interval.blockSignals(True)
        self.face_interval.setValue(self._face_options.get('update_interval', 1))
        self.face_interval.blockSignals(False)
        self._refresh_face_preview()

    def _refresh_face_preview(self):
        if not self._face_selected:
            return
        from lumi import font_catalog
        try:
            self.face_font.setText(font_catalog.label(self._face_options.get("font_family", "face"), self._face_catalog[self._face_selected]))
        except ValueError:
            self.face_font.setText("Choose font…")
        self.face_accent.setText(self._face_options["accent"])
        self._style_background_button(self.face_accent)
        try:
            pixmap = self._face_pixmap(self._face_catalog[self._face_selected], self._face_options, 224)
        except (OSError, ValueError) as exc:
            self.face_status.setText(f"Face preview unavailable: {exc}")
            return
        self.face_preview.setPixmap(pixmap)

    def _submit_face(self):
        if not self._face_selected:
            return
        self._queue_face(self._face_selected, self._face_options)

    def _queue_face(self, face_id, options):
        desired = (face_id, options)
        if self._face_waiting and getattr(self, "_face_desired", None) == desired:
            return
        self._face_generation += 1
        self._face_waiting = True
        self._face_desired = deepcopy(desired)
        self._saved_face_options[face_id] = deepcopy(options)
        name = self._face_catalog.get(face_id, {}).get("name", face_id)
        self.face_status.setText(f"Queued: {name}… You can keep browsing.")
        self.face_retry.hide()
        self._face_clock.start()
        self._update_face_elapsed()
        self.face_elapsed.show()
        self.face_progress.show()
        self._face_feedback_timer.start()
        self.worker.queue_face(self._face_generation, face_id, options)

    def _update_face_elapsed(self):
        if self._face_clock.isValid():
            self.face_elapsed.setText(f"{self._face_clock.elapsed() // 1000}s elapsed")

    def _finish_face_feedback(self):
        self._face_feedback_timer.stop()
        self.face_progress.hide()
        self.face_elapsed.hide()

    def _retry_face(self):
        if not self._face_waiting and getattr(self, "_face_desired", None):
            face_id, options = self._face_desired
            self._queue_face(face_id, deepcopy(options))

    def _choose_face_font(self):
        if not self._face_selected:
            return
        from lumi.font_picker import FontPicker
        from PySide6.QtWidgets import QDialog
        picker = FontPicker(self._face_catalog[self._face_selected], self._face_options, self)
        if picker.exec() == QDialog.DialogCode.Accepted:
            self._face_options = picker.options
            self._refresh_face_preview()
            self._submit_face()

    def _choose_face_background(self):
        if not self._face_selected:
            return
        from lumi.background_ui import BackgroundDialog
        from PySide6.QtWidgets import QDialog
        dialog = BackgroundDialog(self._face_catalog[self._face_selected], self._face_options, self)
        if dialog.exec() == QDialog.DialogCode.Accepted:
            self._face_options = dialog.options
            self._refresh_face_preview()
            self._submit_face()

    def _choose_face_accent(self):
        if not self._face_selected:
            return
        color = QColorDialog.getColor(QColor(self._face_options["accent"]), self, "Face accent")
        if color.isValid():
            self._face_options["accent"] = color.name().upper()
            self._refresh_face_preview()
            self._submit_face()

    def _face_time_changed(self, *_):
        if self._face_selected:
            self._face_options["time_format"] = self.face_time.currentData()
            self._refresh_face_preview()
            self._submit_face()

    def _face_interval_changed(self, value):
        if self._face_selected:
            if value > 1:
                self._face_options['update_interval'] = value
            else:
                self._face_options.pop('update_interval', None)
            self._refresh_face_preview()
            self._submit_face()

    def _on_last_application(self, record, error=''):
        if not hasattr(self, 'face_last_applied'):
            return
        if error:
            self.face_last_applied.setText(f'Application timestamp unavailable: {error}')
            return
        if not record:
            self.face_last_applied.setText('Last applied: not recorded yet')
            return
        try:
            stamp = datetime.fromisoformat(record['applied_at']).astimezone().strftime('%Y-%m-%d %I:%M:%S %p %Z')
            self.face_last_applied.setText(f"Last applied: {record['name']} · {stamp}")
        except (KeyError, TypeError, ValueError, OverflowError):
            self.face_last_applied.setText('Last applied: history unavailable')

    def _face_options_changed(self, *_):
        if self._face_selected:
            self._face_options["frequency_unit"] = self.face_unit.currentText()
            self._refresh_face_preview()
            self._submit_face()

    def _on_face_applying(self, token, face_id):
        if token == self._face_generation:
            name = self._face_catalog.get(face_id, {}).get("name", face_id)
            self.face_status.setText(f"Applying {name}… You can keep browsing.")

    def _on_face_applied(self, token, face_id, status):
        if token != self._face_generation:
            return
        self._face_waiting = False
        self._finish_face_feedback()
        if 'last_applied' in status:
            self._on_last_application(status['last_applied'], status.get('activity_error', ''))
        name = self._face_catalog.get(face_id, {}).get("name", face_id)
        timing = status.get('apply_timing', {})
        suffix = ''
        if isinstance(timing, dict):
            values = [timing.get('operation_ms'), timing.get('queue_ms')]
            import math
            if all(type(value) in (int, float) and math.isfinite(value) and value >= 0 for value in values):
                suffix = f" Sent in {values[0]/1000:.1f}s; waited {values[1]/1000:.1f}s in queue."
                if timing.get('transfer_profile') == 'conservative':
                    suffix += ' The panel used compatibility timing.'
        self.face_status.setText(f"{name} sent to panel.{suffix}" if status.get("state") == "ready" else
                                 "Face saved. The service will restore it when a panel connects.")
        self._on_overlay_applied()

    def _on_face_failed(self, token, face_id, error):
        if token == self._face_generation:
            self._face_waiting = False
            self._finish_face_feedback()
            self.face_retry.show()
            self.face_status.setText(f"Face could not be applied: {error}")

    def _import_face(self):
        from lumi import faces
        path, _ = QFileDialog.getOpenFileName(self, "Import face", "", "Lumi face (*.json *.lumiface)")
        if path:
            try:
                face_id = faces.import_face(path)
                self._reload_faces(face_id)
                self.face_status.setText("Face imported. Click it to apply.")
            except (OSError, ValueError) as exc:
                QMessageBox.warning(self, "Face could not be imported", str(exc))

    def _duplicate_face(self):
        from lumi import faces
        if not self._face_selected:
            return
        name, accepted = QInputDialog.getText(self, "Duplicate face", "Name", text=self.face_name.text()[:59] + " copy")
        if accepted:
            try:
                face_id = faces.duplicate(self._face_selected, name, self._face_options)
                self._reload_faces(face_id)
                self.face_status.setText("Copy created. Click it to apply or export it to share.")
            except (OSError, ValueError) as exc:
                self.face_status.setText(f"Copy could not be created: {exc}")

    def _reset_face_options(self):
        from lumi import faces
        if not self._face_selected:
            return
        self._saved_face_options[self._face_selected] = faces.normalize_options(self._face_catalog[self._face_selected])
        self._show_face(self.face_list.currentItem())
        self._submit_face()

    def _restore_default_face(self):
        from lumi import faces
        self._reload_faces(faces.DEFAULT_FACE_ID)
        self._reset_face_options()

    def _export_face(self):
        from lumi import faces
        if not self._face_selected:
            return
        slug = self._face_catalog[self._face_selected]["id"]
        suffix = ".lumiface" if self._face_catalog[self._face_selected].get("assets") else ".json"
        path, _ = QFileDialog.getSaveFileName(self, "Export face", slug + suffix, "Lumi face (*.json *.lumiface)")
        if path:
            try:
                faces.export_face(self._face_selected, path, self._face_options)
                self.face_status.setText("Face exported with the selected colors and units.")
            except (OSError, ValueError) as exc:
                QMessageBox.warning(self, "Face could not be exported", str(exc))

    def _build_overlay_page(self) -> QWidget:
        from lumi import overlay
        from PySide6.QtCore import QTimer
        w = QWidget()
        lay = QVBoxLayout(w)
        lay.setContentsMargins(18, 18, 18, 12); lay.setSpacing(12)

        cfg = overlay.load_config()

        self.overlay_cb = QCheckBox("Enable overlay over the playing media")
        self.overlay_cb.setToolTip("Persists to the daemon, so it stays on after the GUI closes.")
        self.overlay_cb.toggled.connect(self._on_overlay_toggled)
        lay.addWidget(self.overlay_cb)

        form = QFormLayout()
        self.ov_preset = QComboBox()
        cur = cfg.get("layout") or cfg.get("preset") or "clock"
        for p in overlay.list_layouts():
            self.ov_preset.addItem(p["label"], p["id"])
            if p["id"] == cur:
                self.ov_preset.setCurrentIndex(self.ov_preset.count() - 1)
        if cfg.get("face"):
            self.ov_preset.addItem("Face: " + cfg["face"]["definition"]["name"], "face")
            if cur == "face":
                self.ov_preset.setCurrentIndex(self.ov_preset.count() - 1)
        self.ov_preset.currentIndexChanged.connect(self._on_preset_changed)
        form.addRow("Overlay", self.ov_preset)
        lay.addLayout(form)

        self.ov_stats = QGroupBox("Sensor readouts")
        grid = QGridLayout(self.ov_stats)
        for col, title in enumerate(("Show", "Sensor", "X", "Y", "Font (px)",
                                     "Text color", "Background", "Opacity", "Unit")):
            grid.addWidget(QLabel(title), 0, col)
        self._stat_controls: dict[str, SensorControls] = {}
        self._stat_baseline = overlay.stat_settings(cfg)
        for row, (key, settings) in enumerate(self._stat_baseline.items(), 1):
            enabled = QCheckBox(overlay.STAT_LABELS[key])
            enabled.setChecked(settings["enabled"])
            source = QComboBox()
            source.setMinimumWidth(170)
            source.addItem("Automatic (fastest core)" if key == "cpu.freq" else "Automatic", key)
            if settings["source"] != key:
                source.addItem(settings["source"], settings["source"])
                source.setCurrentIndex(1)
            spins = []
            for name, maximum in (("x", 479), ("y", 479), ("size", 96)):
                spin = QSpinBox()
                spin.setRange(8 if name == "size" else 0, maximum)
                spin.setValue(settings[name])
                spin.setToolTip("Text center in 480 × 480 panel pixels" if name != "size"
                                else "Font size in panel pixels")
                spins.append(spin)
            color = QPushButton(settings["color"])
            color.setStyleSheet(f"color: {settings['color']}")
            color.clicked.connect(lambda _=False, k=key: self._choose_stat_color(k))
            background = QPushButton(settings["background_color"])
            self._style_background_button(background)
            background.clicked.connect(lambda _=False, k=key: self._choose_stat_color(k, True))
            opacity = QSpinBox()
            opacity.setRange(0, 100)
            opacity.setSuffix("%")
            opacity.setValue(settings["background_opacity"])
            opacity.setToolTip("Background opacity: 0% transparent, 100% solid. Text stays opaque.")
            unit = QComboBox()
            if key == "cpu.freq":
                unit.addItems(["MHz", "GHz"])
                unit.setCurrentText(settings["unit"])
                unit.setToolTip("CPU frequency display unit")
            else:
                unit.addItem("°C")
                unit.setEnabled(False)
            controls = SensorControls(enabled, source, *spins, color, background, opacity, unit)
            self._stat_controls[key] = controls
            for col, control in enumerate(controls):
                grid.addWidget(control, row, col)
            enabled.toggled.connect(self._save_stat_settings)
            source.currentIndexChanged.connect(self._save_stat_settings)
            for spin in spins:
                spin.valueChanged.connect(self._save_stat_settings)
            opacity.valueChanged.connect(self._save_stat_settings)
            unit.currentIndexChanged.connect(self._save_stat_settings)
        refresh = QPushButton("Refresh available sensors")
        refresh.clicked.connect(self._discover_stat_sensors)
        grid.addWidget(refresh, 4, 0, 1, 2)
        self.ov_sensor_status = QLabel("Automatic selection; unavailable readings show --.")
        self.ov_sensor_status.setWordWrap(True)
        grid.addWidget(self.ov_sensor_status, 4, 2, 1, 7)
        self.ov_stats.setVisible(cur == "sensors")
        lay.addWidget(self.ov_stats)

        # Explicit Apply: cleanly (re)establish the selected overlay on the panel
        # with the UI locked. Changing the dropdown only updates the preview +
        # persists the choice (no live push — that accumulated corruption).
        self.ov_apply = QPushButton("Apply Overlay to Panel")
        self.ov_apply.setObjectName("primary")
        self.ov_apply.setToolTip("Replace the panel overlay with the current settings "
                                 "while keeping the media playing.")
        self.ov_apply.clicked.connect(self._on_apply_overlay)
        lay.addWidget(self.ov_apply)

        # Live WYSIWYG preview of the selected overlay — composed over a dark
        # round background via the same render path the device uses, refreshed
        # each second so clocks tick and stats update.
        pl = QLabel("Preview"); pl.setObjectName("h2")
        lay.addWidget(pl)
        self.ov_preview = QLabel()
        self.ov_preview.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self.ov_preview.setMinimumSize(190, 190)
        self.ov_preview.setStyleSheet(
            "QLabel{background:#15151a;border:1px solid #2e2e38;border-radius:14px;}")
        lay.addWidget(self.ov_preview, alignment=Qt.AlignmentFlag.AlignCenter)

        lay.addStretch(1)
        hint = QLabel("Pick an overlay from the list. Drop a JSON file in "
                      "~/.config/lumi/overlays/ to add your own.")
        hint.setObjectName("dim"); hint.setWordWrap(True)
        lay.addWidget(hint)

        self._ov_preview_timer = QTimer(self)
        self._ov_preview_timer.timeout.connect(self._refresh_ov_preview)
        self._ov_preview_timer.start(1000)
        # Initial state is display-only. connect_dev owns resume + autostart;
        # emitting toggled here queued a second connection/start before resume.
        self.overlay_cb.blockSignals(True)
        self.overlay_cb.setChecked(bool(cfg.get("enabled")))
        self.overlay_cb.blockSignals(False)
        self._refresh_ov_preview()
        if cur == "sensors" and not hasattr(self, "tabs"):
            self._discover_stat_sensors()
        return w

    def _refresh_ov_preview(self):
        """Render the currently-selected overlay into the Overlay-tab preview."""
        from lumi import overlay
        from PIL import Image, ImageDraw, ImageQt
        if hasattr(self, "tabs") and (not self.isVisible() or self.isMinimized() or not hasattr(self, "overlay_page") or self.tabs.currentWidget() is not self.overlay_page):
            return
        try:
            pid = self.ov_preset.currentData() or "clock"
            cfg = overlay.load_config()
            cfg["layout"] = pid
            layer = overlay.render_layer(cfg, 480, datetime.now())
            bg = Image.new("RGBA", (480, 480), (15, 15, 22, 255))
            comp = Image.alpha_composite(bg, layer)
            mask = Image.new("L", (480, 480), 0)
            ImageDraw.Draw(mask).ellipse([2, 2, 477, 477], fill=255)
            comp.putalpha(mask)
            comp = comp.resize((184, 184))
            self.ov_preview.setPixmap(QPixmap.fromImage(ImageQt.ImageQt(comp)))
        except Exception as e:
            logger.warning(f"overlay preview: {e}")

    def _on_preset_changed(self, _idx: int):
        """Layout changed in the dropdown — update the live preview and persist
        the choice. Use the Apply button to push it to the panel (a clean,
        locked re-establishment; live switching accumulated device-side
        corruption)."""
        from lumi import overlay
        pid = self.ov_preset.currentData()
        if pid:
            overlay.set_layout(pid)
        self.ov_stats.setVisible(pid == "sensors")
        if pid == "sensors":
            self._discover_stat_sensors()
        self._refresh_ov_preview()

    def _save_stat_settings(self, *_):
        from lumi import overlay
        stats = {}
        for key, controls in self._stat_controls.items():
            stats[key] = {
                "enabled": controls.enabled.isChecked(),
                "source": controls.source.currentData(),
                "x": controls.x.value(), "y": controls.y.value(),
                "size": controls.size.value(), "color": controls.color.text(),
                "background_color": controls.background.text(),
                "background_opacity": controls.opacity.value(),
            }
            if key == "cpu.freq":
                stats[key]["unit"] = controls.unit.currentText()
        changes = {key: {name: value for name, value in settings.items()
                         if value != self._stat_baseline.get(key, {}).get(name)}
                   for key, settings in stats.items()}
        changes = {key: settings for key, settings in changes.items() if settings}
        if changes:
            overlay.set_stat_settings(changes)
            self._stat_baseline = stats
        self._refresh_ov_preview()

    @staticmethod
    def _style_background_button(button):
        color = QColor(button.text())
        ink = "#000000" if color.lightnessF() > .5 else "#FFFFFF"
        button.setStyleSheet(f"background-color: {color.name()}; color: {ink};")

    def _choose_stat_color(self, key, background=False):
        controls = self._stat_controls[key]
        button = controls.background if background else controls.color
        color = QColorDialog.getColor(QColor(button.text()), self,
                                      "Background color" if background else "Readout color")
        if color.isValid():
            button.setText(color.name().upper())
            if background:
                self._style_background_button(button)
            else:
                button.setStyleSheet(f"color: {color.name()}")
            self._save_stat_settings()

    def _discover_stat_sensors(self):
        """Poll in a background thread so slow driver utilities do not freeze Qt."""
        from concurrent.futures import ThreadPoolExecutor
        from lumi.sensors import Metrics
        if getattr(self, "_sensor_scan", None) is not None:
            return
        self.ov_sensor_status.setText("Detecting sensors…")
        def scan():
            metrics = Metrics()
            metrics.poll()
            return metrics.snapshot()
        self._sensor_executor = ThreadPoolExecutor(max_workers=1)
        self._sensor_scan = self._sensor_executor.submit(scan)
        self._sensor_scan_timer = QTimer(self)
        self._sensor_scan_timer.timeout.connect(self._finish_sensor_scan)
        self._sensor_scan_timer.start(100)

    def _finish_sensor_scan(self):
        if self._sensor_scan is None or not self._sensor_scan.done():
            return
        self._sensor_scan_timer.stop()
        self._sensor_scan_timer.deleteLater()
        try:
            samples = self._sensor_scan.result()
            for key, controls in self._stat_controls.items():
                combo = controls.source
                selected = combo.currentData()
                combo.blockSignals(True)
                combo.clear()
                combo.addItem("Automatic (fastest core)" if key == "cpu.freq" else "Automatic", key)
                for name, sample in sorted(samples.items()):
                    if name == key:
                        continue
                    if (key == "cpu.freq" and sample.unit == "MHz") or (
                            key != "cpu.freq" and sample.unit == "°C"):
                        combo.addItem(name, name)
                idx = combo.findData(selected)
                if idx < 0:
                    combo.addItem(f"{selected} (unavailable)", selected)
                    idx = combo.count() - 1
                combo.setCurrentIndex(idx)
                combo.blockSignals(False)
            self.ov_sensor_status.setText("Sensors refreshed. Choose a sensor, then Apply to Panel.")
        except Exception as e:
            self.ov_sensor_status.setText(f"Sensor discovery failed: {e}")
        finally:
            self._sensor_executor.shutdown(wait=False)
            self._sensor_scan = None

    def _on_apply_overlay(self):
        """Push the selected overlay to the panel via a clean, locked
        re-establishment (runs on the worker thread; the busy/progress dialog
        locks the UI for the whole operation)."""
        from PySide6.QtCore import QMetaObject, Qt
        QMetaObject.invokeMethod(self.worker, "apply_overlay",
                                 Qt.ConnectionType.QueuedConnection)

    def _on_overlay_applied(self):
        """After a clean Apply: sync the enable checkbox + media-preview overlay
        to the persisted config."""
        from lumi import overlay
        try:
            cfg = overlay.load_config()
            on = bool(cfg.get("enabled"))
        except Exception:
            cfg, on = {}, False
        if cfg.get("face"):
            label = "Face: " + cfg["face"]["definition"]["name"]
            index = self.ov_preset.findData("face")
            if index < 0:
                self.ov_preset.addItem(label, "face")
            else:
                self.ov_preset.setItemText(index, label)
        index = self.ov_preset.findData(cfg.get("layout"))
        if index >= 0:
            self.ov_preset.blockSignals(True)
            self.ov_preset.setCurrentIndex(index)
            self.ov_preset.blockSignals(False)
        self.ov_stats.setVisible(cfg.get("layout") == "sensors")
        self.overlay_cb.blockSignals(True)
        self.overlay_cb.setChecked(on)
        self.overlay_cb.blockSignals(False)
        self.preview.set_overlay_enabled(on and self.isVisible() and not self.isMinimized() and self.tabs.currentWidget() is self.media_page)
        self._refresh_ov_preview()

    def _on_tab_changed(self, *_):
        if self.tabs.currentWidget() is self.face_page and not self._setup_seen:
            from lumi import gui_settings
            try:
                gui_settings.finish_setup()
                self._setup_seen = True
            except (OSError, ValueError) as exc:
                self.setup_page.summary.setText(f"Desktop preferences could not be saved: {exc}")
        self._on_overlay_applied()
        visible = self.isVisible() and not self.isMinimized() and self.tabs.currentWidget() is self.media_page
        self.preview.set_animation_enabled(visible)
        self._sync_preview_activity()
        if visible:
            pending = getattr(self, "_pending_preview_path", None)
            if pending:
                self._on_preview_request(pending)
            self._call("refresh_media")
        if self.isVisible() and not self.isMinimized() and self.tabs.currentWidget() is self.overlay_page and self.ov_preset.currentData() == "sensors":
            self._discover_stat_sensors()

    def _sync_preview_activity(self):
        if not all(hasattr(self, key) for key in ('tabs', 'media_page', 'overlay_page', 'preview', 'overlay_cb')):
            return
        visible = self.isVisible() and not self.isMinimized()
        media_visible = visible and self.tabs.currentWidget() is self.media_page
        if self.preview._animations_enabled != media_visible:
            self.preview.set_animation_enabled(media_visible)
        overlay_visible = media_visible and self.overlay_cb.isChecked()
        if self.preview._overlay_on != overlay_visible:
            self.preview.set_overlay_enabled(overlay_visible)
        timer = getattr(self, '_ov_preview_timer', None)
        if timer is not None:
            if visible and self.tabs.currentWidget() is self.overlay_page:
                timer.start(1000)
            else:
                timer.stop()
        if media_visible and getattr(self, '_pending_preview_path', None):
            self._on_preview_request(self._pending_preview_path)

    def changeEvent(self, event):
        super().changeEvent(event)
        if event.type() == QEvent.Type.WindowStateChange:
            self._sync_preview_activity()

    def showEvent(self, event):
        super().showEvent(event)
        self._sync_preview_activity()

    def hideEvent(self, event):
        super().hideEvent(event)
        self._sync_preview_activity()

    # --- UI helpers --------------------------------------------------------

    def _log(self, msg: str):
        if msg.startswith("Service"):
            self.setup_page.service_status.setText(msg)
        self.logw.addItem(msg); self.logw.scrollToBottom()

    def _set_busy(self, on: bool):
        self.slider.setEnabled(not on)
        # Lock the overlay controls too (Apply/connect/upload must not race with
        # an overlay switch — and the device can't be overwhelmed mid-transfer).
        for w in (getattr(self, "ov_apply", None), getattr(self, "ov_preset", None),
                  getattr(self, "ov_stats", None),
                  getattr(self, "overlay_cb", None)):
            if w is not None:
                w.setEnabled(not on)
        if on:
            # Blocking modal progress dialog — only shown for slow ops (busy is
            # emitted solely by connect/upload/apply/delete). Indeterminate until
            # a progress signal makes it determinate. No cancel button: these
            # ops can't be safely aborted mid-serial-transfer.
            if self._prog is None:
                self._prog = QProgressDialog("Working…", "", 0, 100, self)
                self._prog.setWindowModality(Qt.WindowModality.WindowModal)
                self._prog.setMinimumDuration(0)
                self._prog.setCancelButton(None)
                self._prog.setAutoClose(False)
                self._prog.setAutoReset(False)
            self._prog.setLabelText("Working…")
            self._prog.setRange(0, 0)   # indeterminate busy bar
            self._prog.setValue(0)
            self._prog.show()
        elif self._prog is not None:
            self._prog.reset()
            self._prog.hide()

    def _on_connected(self, info: str):
        self.status_label.setText(info)
        self.setup_page.service_status.setText(info)
        self._on_overlay_applied()

    def _on_media(self, files: list):
        self.media.clear()
        for f in files:
            self.media.addItem(f)

    def _on_brightness_value(self, level: int):
        # Sync the slider to the persisted value without re-firing the command.
        self.slider.blockSignals(True)
        self.slider.setValue(level)
        self.bright_val.setText(f"{level}%")
        self.slider.blockSignals(False)

    def _on_capacity(self, text: str):
        self.usage_label.setText("💾  " + text)

    def _on_now_playing(self, name: str):
        self.now_label.setText(f"▶  Now playing: {name}" if name else "Nothing playing")

    def _on_preview_request(self, device_path: str):
        """Restore the preview from the local copy of a device file (reopen /
        play-from-list), so the preview matches what's actually on the panel."""
        if not self.isVisible() or self.isMinimized() or self.tabs.currentWidget() is not self.media_page:
            self._pending_preview_path = device_path
            return
        self._pending_preview_path = None
        local = M.local_copy_path(device_path)
        if local.exists():
            self.preview.load_file(str(local))
            self._loaded_path = str(local)
            self._log(f"Preview restored: {local.name}")
        else:
            self.preview.show_placeholder("No preview available")
            self._loaded_path = None
            self._log(f"No local preview for {device_path.rsplit('/', 1)[-1]}")

    def _on_progress(self, stage: str, frac: float):
        if self._prog is None:
            return
        self._prog.setLabelText(stage)
        if frac >= 0.0:
            self._prog.setRange(0, 100)
            self._prog.setValue(int(frac * 100))
        else:
            self._prog.setRange(0, 0)   # indeterminate

    # --- actions -----------------------------------------------------------

    def _load_media(self):
        dialog = PreviewFileDialog(
            self, "Choose media to preview",
            "", "Media (*.png *.jpg *.jpeg *.bmp *.gif *.mp4 *.mov *.avi *.mkv *.webm)"
        )
        dialog.setViewMode(QFileDialog.ViewMode.List)
        if dialog.exec() == QFileDialog.DialogCode.Accepted:
            path = dialog.selectedFiles()[0] if dialog.selectedFiles() else ""
            if path:
                self._loaded_path = path
                self.preview.load_file(path)
                self._log(f"Loaded {path} — position it, then Apply.")

    def _apply(self):
        """Render the preview framing (position + rotation) and send to panel."""
        if not self._loaded_path:
            self._log("Load media first.")
            return
        # Hand geometry + rotation to the worker, then run apply_positioned.
        self.worker._geom = self.preview.render_geom()
        self.worker._rotate = int(self.rotate.currentText())
        self._invoke("apply_positioned", self._loaded_path)

    def _power_off(self):
        """Actually power down the panel (TURNOFF) — it'll drop off USB and sleep."""
        self._call("power_off")
        self._log("Panel powered off (USB link will drop).")

    def _refresh(self):
        self._call("refresh_media")

    def _on_lib_mode(self):
        """Switch the library list between Videos and Images."""
        self.worker._lib_mode = "image" if self.lib_mode.currentText() == "Images" else "video"
        self._refresh()

    def _on_overlay_toggled(self, on: bool):
        """Start/stop the live overlay on the worker thread; also mirror it into
        the media preview (WYSIWYG over the loaded media)."""
        from PySide6.QtCore import QMetaObject, Qt, Q_ARG
        self.preview.set_overlay_enabled(on and self.tabs.currentWidget() is self.media_page)
        QMetaObject.invokeMethod(self.worker, "set_overlay_enabled",
                                 Qt.ConnectionType.QueuedConnection,
                                 Q_ARG("bool", bool(on)))

    def _play_selected(self):
        """Play the currently selected list item (dedicated button, not a click)."""
        items = self.media.selectedItems()
        if not items:
            self._log("Select a file to play first.")
            return
        self._invoke("play", items[0].text())

    def _delete(self):
        """Delete the selected file(s) from the device after confirmation."""
        items = self.media.selectedItems()
        if not items:
            self._log("Select one or more files to delete first.")
            return
        names = [it.text() for it in items]
        what = names[0] if len(names) == 1 else f"{len(names)} files"
        if self._confirm_delete(what):
            # Hand the names to the worker, then invoke the no-arg slot (avoids
            # marshalling a list through QMetaObject.invokeMethod).
            self.worker._del_names = names
            self._call("delete_files")

    def _confirm_delete(self, what: str) -> bool:
        # This is a UI confirmation sentence, not an SQL statement.
        b = QMessageBox.warning(
            self, "Delete from device",
            f"Delete {what} from the device?\nThis cannot be undone.",  # nosec B608
            QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.Cancel,
            QMessageBox.StandardButton.Cancel,
        )
        return b == QMessageBox.StandardButton.Yes

    def _call(self, method: str):
        from PySide6.QtCore import QMetaObject, Qt
        QMetaObject.invokeMethod(self.worker, method, Qt.ConnectionType.QueuedConnection)

    def _invoke(self, method: str, arg):
        _invoke_method(self.worker, method, arg)

    def closeEvent(self, event):
        """Detach the client; the service keeps playback and overlays running."""
        from PySide6.QtCore import QCoreApplication, QMetaObject, Qt
        if getattr(self, "_closing", False):
            event.accept()
            return
        self._closing = True
        self._face_feedback_timer.stop()
        self.setup_page.shutdown()
        self.worker.cancel_pending_faces()
        self._ov_preview_timer.stop()
        self.preview.set_overlay_enabled(False)
        self.preview._stop_movie()
        logging.getLogger("lumi").removeHandler(self._log_handler)
        if getattr(self, "_sensor_scan", None) is not None:
            self._sensor_scan_timer.stop()
            self._sensor_executor.shutdown(wait=False, cancel_futures=True)
            self._sensor_scan = None
        QCoreApplication.processEvents()
        # Finish the client request and stop its status timer on its own thread.
        # Accepted service operations continue independently of the window.
        if self.thread.isRunning():
            try:
                QMetaObject.invokeMethod(self.worker, "release_panel",
                                         Qt.ConnectionType.BlockingQueuedConnection)
            except Exception:
                pass
        self.thread.quit()
        self.thread.wait(2000)
        super().closeEvent(event)


# Q_ARG helper for str/int args
def _invoke_method(worker, method, arg):
    from PySide6.QtCore import QMetaObject, Qt, Q_ARG
    t = "QString" if isinstance(arg, str) else "int"
    QMetaObject.invokeMethod(worker, method, Qt.ConnectionType.QueuedConnection, Q_ARG(t, arg))


def main():
    import sys
    import signal
    app = QApplication(sys.argv)
    app.setApplicationName("Lumi")
    app.setDesktopFileName("lumi")
    if LOGO_PATH.exists():
        app.setWindowIcon(QIcon(str(LOGO_PATH)))
    else:
        app.setWindowIcon(QIcon.fromTheme("video-display"))
    from lumi.theme import apply_theme
    apply_theme(app)
    from lumi.storage import ConfigError
    try:
        w = MainWindow()
    except (ConfigError, OSError) as exc:
        QMessageBox.critical(None, "Lumi settings could not be loaded", str(exc))
        return 2
    # Close the UI cleanly on signals. The service keeps its serial session.
    signal.signal(signal.SIGTERM, lambda *_: w.close())
    signal.signal(signal.SIGINT, lambda *_: w.close())
    w.show()
    try:
        return app.exec()
    finally:
        # Also stop the client thread when the event loop exits directly.
        if not getattr(w, "_closing", False):
            w.close()
        w.thread.quit()
        w.thread.wait(2000)


if __name__ == "__main__":
    import sys
    sys.exit(main())
