"""Background diagnostics and actionable setup guidance for the desktop app."""
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict
import json

from PySide6.QtCore import QTimer, Qt, Signal
from PySide6.QtWidgets import QApplication, QHBoxLayout, QLabel, QPushButton, QTreeWidget, QTreeWidgetItem, QVBoxLayout, QWidget

from lumi import diagnostics


class SetupPage(QWidget):
    open_faces = Signal()
    reconnect = Signal()

    def __init__(self, parent=None):
        super().__init__(parent)
        self._executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix="lumi-setup")
        self._future = None
        self._closed = False
        self._report = None
        layout = QVBoxLayout(self)
        layout.setContentsMargins(18, 18, 18, 12)
        title = QLabel("Set up Lumi"); title.setObjectName("h2")
        layout.addWidget(title)
        intro = QLabel("Connect your 2.1-inch round LCD panel, then choose a Face or load media. "
                       "Lumi connects in the background. These checks inspect installed tools, service health, and USB permissions.")
        intro.setWordWrap(True)
        layout.addWidget(intro)
        self.summary = QLabel("Checking your setup…")
        self.summary.setWordWrap(True)
        self.summary.setTextFormat(Qt.TextFormat.PlainText)
        layout.addWidget(self.summary)
        self.results = QTreeWidget()
        self.results.setHeaderLabels(["Status", "Check", "Details and next steps"])
        self.results.setRootIsDecorated(False)
        self.results.setWordWrap(True)
        self.results.setColumnWidth(0, 90)
        self.results.setColumnWidth(1, 100)
        layout.addWidget(self.results, 1)
        self.service_status = QLabel("Connecting to the panel service…")
        self.service_status.setTextFormat(Qt.TextFormat.PlainText)
        self.service_status.setWordWrap(True)
        layout.addWidget(self.service_status)
        tips = QLabel("Install or repair system integration with ./install.sh from your Lumi download, then reconnect the panel. "
                      "For connection problems, inspect journalctl --user -u lumi. "
                      "Sample Face previews are available without a panel. Review the report before sharing device paths.")
        tips.setWordWrap(True)
        layout.addWidget(tips)
        actions = QHBoxLayout()
        self.refresh_button = QPushButton("Refresh checks")
        self.copy_button = QPushButton("Copy report"); self.copy_button.setEnabled(False)
        reconnect = QPushButton("Reconnect panel")
        faces = QPushButton("Open Faces"); faces.setObjectName("primary")
        actions.addWidget(self.refresh_button); actions.addWidget(self.copy_button)
        actions.addWidget(reconnect); actions.addStretch(1); actions.addWidget(faces)
        layout.addLayout(actions)
        self.refresh_button.clicked.connect(self.start_checks)
        self.copy_button.clicked.connect(self.copy_report)
        reconnect.clicked.connect(self.reconnect.emit)
        faces.clicked.connect(self.open_faces.emit)
        self._timer = QTimer(self)
        self._timer.setInterval(50)
        self._timer.timeout.connect(self._poll)

    def showEvent(self, event):
        super().showEvent(event)
        if self._report is None:
            self.start_checks()

    def start_checks(self):
        if self._closed or self._future is not None:
            return
        self.summary.setText("Checking your setup…")
        self.refresh_button.setEnabled(False)
        self.copy_button.setEnabled(False)
        self._future = self._executor.submit(diagnostics.collect_checks, desktop=True)
        self._timer.start()

    def _poll(self):
        if self._closed or self._future is None or not self._future.done():
            return
        self._timer.stop()
        future, self._future = self._future, None
        try:
            checks = future.result()
        except Exception as exc:
            checks = [diagnostics.Check("diagnostics", "error", f"Checks could not finish ({type(exc).__name__})",
                                        "Run lumi doctor --desktop in a terminal for details, then refresh.")]
        self.results.clear()
        for check in checks:
            detail = check.message + ("\n" + check.remedy if check.remedy else "")
            self.results.addTopLevelItem(QTreeWidgetItem([check.status.upper(), check.name, detail]))
        errors = sum(check.status == "error" for check in checks)
        warnings = sum(check.status == "warning" for check in checks)
        self.summary.setText(f"{errors} setup issue(s) need attention. Follow the steps below, then refresh." if errors else
                             (f"Required tools are ready. Review {warnings} warning(s) below." if warnings else
                              "Setup checks passed. Open Faces to choose your display."))
        self._report = {"schema_version": 1, "ok": not errors, "checks": [asdict(check) for check in checks]}
        self.refresh_button.setEnabled(True)
        self.copy_button.setEnabled(True)

    def copy_report(self):
        if self._report is not None:
            QApplication.clipboard().setText(json.dumps(self._report, indent=2))

    def shutdown(self):
        self._closed = True
        self._timer.stop()
        if self._future is not None:
            self._future.cancel()
        self._executor.shutdown(wait=False, cancel_futures=True)
