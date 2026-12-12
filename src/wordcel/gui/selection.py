"""Explicit selection copy with a bounded wait and clipboard restoration."""
import sys
from time import monotonic

from PyQt6.QtCore import QObject, QTimer, QMimeData, pyqtSignal
from PyQt6.QtWidgets import QApplication


class SelectionCapture(QObject):
    completed = pyqtSignal(str)
    unavailable = pyqtSignal(bool)
    copy_pending = pyqtSignal()

    def __init__(self, parent=None):
        super().__init__(parent)
        self.pending = False
        self.timer = QTimer(self)
        self.timer.setInterval(15)
        self.timer.timeout.connect(self.poll)
        self.original = None
        self.foreground = None
        if sys.platform == "win32":
            import ctypes
            from ctypes import wintypes
            self.user32 = ctypes.WinDLL("user32", use_last_error=True)
            self.user32.GetForegroundWindow.restype = wintypes.HWND
            self.user32.GetClipboardOwner.restype = wintypes.HWND
            self.user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
            self.user32.GetClipboardSequenceNumber.restype = wintypes.DWORD
        elif sys.platform == "darwin":
            self.user32 = _MacSelectionInput()

    def start(self, wait_for_modifiers=False, *, copy_timeout=.45, search_popup=None):
        if self.pending or QApplication.activeWindow() is not None:
            return
        if sys.platform not in ("win32", "darwin"):
            clipboard = QApplication.clipboard()
            text = clipboard.text(clipboard.Mode.Selection) if clipboard.supportsSelection() else ""
            if text.strip():
                self.completed.emit(text[:2000])
            else:
                self.unavailable.emit(True)
            return
        self.foreground = self.user32.GetForegroundWindow()
        self.search_popup = search_popup if sys.platform == "win32" else None
        self.opening_popup = False
        self.copy_timeout = copy_timeout
        self.timer.setInterval(5 if copy_timeout <= .05 else 15)
        self.waiting = wait_for_modifiers
        if wait_for_modifiers:
            self.pending = True
            self.deadline = monotonic() + 1.5
            self.timer.start()
            self.poll()
            return
        self.copy()

    def copy(self):
        # Do not release modifiers the reader is holding or copy into a new foreground app.
        if any(self.user32.GetAsyncKeyState(key) & 0x8000 for key in (0x10, 0x11, 0x12, 0x5B, 0x5C)):
            self.cancel()
            self.unavailable.emit(False)
            return
        self.waiting = False
        self.sequence = self.user32.GetClipboardSequenceNumber()
        mime = QApplication.clipboard().mimeData()
        self.original = QMimeData()
        if mime:
            for name in mime.formats():
                self.original.setData(name, mime.data(name))
        self.pending = True
        from pynput.keyboard import Controller, Key, KeyCode
        keys = Controller()
        modifier = Key.cmd if sys.platform == "darwin" else Key.ctrl
        copy_key = KeyCode.from_vk(0x43 if sys.platform == "win32" else 8)
        try:
            keys.press(modifier)
            try:
                keys.press(copy_key)
                keys.release(copy_key)
            finally:
                keys.release(modifier)
        except Exception:
            self.cancel()
            self.unavailable.emit(True)
            return
        sent = monotonic()
        self.deadline = sent + self.copy_timeout
        self.open_after = sent + .05
        self.timer.start()

    def _source_owns_clipboard(self):
        import ctypes
        from ctypes import wintypes

        def process(handle):
            pid = wintypes.DWORD()
            if handle:
                self.user32.GetWindowThreadProcessId(handle, ctypes.byref(pid))
            return pid.value
        owner = process(self.user32.GetClipboardOwner())
        return bool(owner) and owner == process(self.foreground)

    def poll(self):
        foreground = self.user32.GetForegroundWindow()
        if foreground != self.foreground and not (self.opening_popup and foreground == self.search_popup):
            self.cancel()
            self.unavailable.emit(False)
            return
        if self.waiting:
            if monotonic() >= self.deadline:
                self.cancel()
                self.unavailable.emit(False)
            elif not any(self.user32.GetAsyncKeyState(key) & 0x8000 for key in (0x10, 0x11, 0x12, 0x5B, 0x5C)):
                self.copy()
            return
        sequence = self.user32.GetClipboardSequenceNumber()
        if sequence != self.sequence:
            # After Search takes focus, another copy must not replace its input
            # or be overwritten when restoring the original clipboard.
            if self.opening_popup and not self._source_owns_clipboard():
                self.cancel()
                self.unavailable.emit(False)
                return
            text = QApplication.clipboard().text()
            if self.user32.GetClipboardSequenceNumber() != sequence:
                self.cancel()
                self.unavailable.emit(not self.opening_popup)
                return
            QApplication.clipboard().setMimeData(self.original)
            self.original = None
            self.cancel()
            if text.strip() and len(text) <= 2000:
                self.completed.emit(text)
            else:
                self.unavailable.emit(True)
        elif monotonic() >= self.deadline:
            self.cancel()
            self.unavailable.emit(True)
        elif self.search_popup and not self.opening_popup and monotonic() >= self.open_after:
            self.opening_popup = True
            self.copy_pending.emit()

    def cancel(self):
        self.timer.stop()
        self.pending = False
        if self.original is not None:
            self.original.deleteLater()
            self.original = None


class _MacSelectionInput:
    def GetForegroundWindow(self):
        from AppKit import NSWorkspace
        return NSWorkspace.sharedWorkspace().frontmostApplication().processIdentifier()

    def GetClipboardSequenceNumber(self):
        from AppKit import NSPasteboard
        return NSPasteboard.generalPasteboard().changeCount()

    def GetAsyncKeyState(self, key):
        from Quartz import CGEventSourceKeyState, kCGEventSourceStateCombinedSessionState
        codes = {0x10: (56, 60), 0x11: (59, 62), 0x12: (58, 61), 0x5B: (55,), 0x5C: (54,)}
        return 0x8000 if any(CGEventSourceKeyState(kCGEventSourceStateCombinedSessionState, code)
                            for code in codes.get(key, ())) else 0
