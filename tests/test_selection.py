import os
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch

from PyQt6.QtCore import QMimeData
from PyQt6.QtWidgets import QApplication
from pynput.keyboard import KeyCode
from wordcel.gui.selection import SelectionCapture


class SelectionTests(unittest.TestCase):
    def test_mac_copy_uses_physical_c_even_when_typing_layout_is_not_latin(self):
        with patch("wordcel.gui.selection.sys.platform", "darwin"), \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch("pynput.keyboard.Controller") as controller:
            self.capture.start()
        controller.return_value.press.assert_any_call(KeyCode.from_vk(8))
        controller.return_value.release.assert_any_call(KeyCode.from_vk(8))

    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def setUp(self):
        self.capture = SelectionCapture()
        self.capture.user32 = Mock()
        self.capture.user32.GetAsyncKeyState.return_value = 0
        self.capture.user32.GetForegroundWindow.return_value = 123
        self.capture.user32.GetClipboardSequenceNumber.return_value = 10
        self.values = []
        self.capture.completed.connect(self.values.append)

    def tearDown(self):
        self.capture.cancel()

    def test_selection_restores_rich_clipboard_and_timeout_rejects_old_text(self):
        mime = QMimeData()
        mime.setText("old clipboard")
        mime.setHtml("<b>old clipboard</b>")
        with patch("wordcel.gui.selection.sys.platform", "win32"), \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch.object(QApplication, "clipboard") as clipboard, patch("pynput.keyboard.Controller"):
            clipboard.return_value.mimeData.return_value = mime
            self.capture.start()
            self.capture.deadline = 0
            self.capture.poll()
            self.assertEqual(self.values, [])
            clipboard.return_value.setMimeData.assert_not_called()
            self.capture.start()
            clipboard.return_value.text.return_value = "kitap"
            self.capture.user32.GetClipboardSequenceNumber.return_value = 11
            self.capture.poll()
            restored = clipboard.return_value.setMimeData.call_args.args[0]
            self.assertEqual(restored.html(), "<b>old clipboard</b>")
            self.assertEqual(self.values, ["kitap"])

    def test_shortcut_waits_for_modifiers_and_cancels_on_focus_change(self):
        with patch("wordcel.gui.selection.sys.platform", "win32"), \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch("pynput.keyboard.Controller") as controller:
            self.capture.user32.GetAsyncKeyState.return_value = 0x8000
            self.capture.start(wait_for_modifiers=True)
            self.capture.poll()
            controller.assert_not_called()
            self.capture.user32.GetAsyncKeyState.return_value = 0
            self.capture.poll()
            controller.return_value.press.assert_called()
            self.capture.cancel()
            controller.reset_mock()
            self.capture.user32.GetAsyncKeyState.return_value = 0x8000
            self.capture.start(wait_for_modifiers=True)
            self.capture.user32.GetForegroundWindow.return_value = 456
            self.capture.poll()
            controller.assert_not_called()
            self.assertFalse(self.capture.pending)

    def test_copy_completes_on_arrival_and_restores_clipboard_within_default_timeout(self):
        for delay in (.02, .2):
            with self.subTest(delay=delay):
                mime = QMimeData()
                mime.setText("old clipboard")
                mime.setHtml("<b>old clipboard</b>")
                self.values.clear()
                self.capture.user32.GetClipboardSequenceNumber.return_value = 10
                unavailable = Mock()
                self.capture.unavailable.connect(unavailable)
                with patch("wordcel.gui.selection.sys.platform", "win32"), \
                        patch.object(QApplication, "activeWindow", return_value=None), \
                        patch.object(QApplication, "clipboard") as clipboard, \
                        patch("pynput.keyboard.Controller"), \
                        patch("wordcel.gui.selection.monotonic", return_value=10) as clock:
                    clipboard.return_value.mimeData.return_value = mime
                    self.capture.start(wait_for_modifiers=True)
                    clock.return_value = 10 + delay
                    self.capture.poll()
                    self.assertTrue(self.capture.pending)
                    clipboard.return_value.text.return_value = "selected phrase"
                    self.capture.user32.GetClipboardSequenceNumber.return_value = 11
                    self.capture.poll()
                    self.assertFalse(self.capture.pending)
                    self.assertEqual(self.values, ["selected phrase"])
                    restored = clipboard.return_value.setMimeData.call_args.args[0]
                    self.assertEqual(restored.text(), "old clipboard")
                    self.assertEqual(restored.html(), "<b>old clipboard</b>")
                    unavailable.assert_not_called()
                self.capture.unavailable.disconnect(unavailable)

    def test_fast_capture_times_out_without_reusing_or_overwriting_clipboard(self):
        unavailable = Mock()
        self.capture.unavailable.connect(unavailable)
        with patch("wordcel.gui.selection.sys.platform", "win32"), \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch.object(QApplication, "clipboard") as clipboard, \
                patch("pynput.keyboard.Controller"), \
                patch("wordcel.gui.selection.monotonic", return_value=10) as clock:
            clipboard.return_value.mimeData.return_value = None
            self.capture.start(wait_for_modifiers=True, copy_timeout=.05)
            self.assertFalse(self.capture.waiting)
            clock.return_value = 10.04
            self.capture.poll()
            self.assertTrue(self.capture.pending)
            clock.return_value = 10.06
            self.capture.poll()
            self.assertFalse(self.capture.pending)
            unavailable.assert_called_once_with(True)
            self.assertEqual(self.values, [])
            clipboard.return_value.setMimeData.assert_not_called()

    def test_search_can_take_focus_while_waiting_for_the_source_app(self):
        opened = Mock()
        self.capture.copy_pending.connect(opened)
        with patch("wordcel.gui.selection.sys.platform", "win32"), \
                patch.object(QApplication, "activeWindow", return_value=None), \
                patch.object(QApplication, "clipboard") as clipboard, patch("pynput.keyboard.Controller"), \
                patch("wordcel.gui.selection.monotonic", return_value=10) as clock:
            clipboard.return_value.mimeData.return_value = None
            clipboard.return_value.text.return_value = "delayed"
            for owner, expected in ((123, ["delayed"]), (789, [])):
                self.values.clear()
                opened.reset_mock()
                clipboard.reset_mock()
                self.capture.user32.GetForegroundWindow.return_value = 123
                self.capture.user32.GetClipboardSequenceNumber.return_value = 10
                self.capture.user32.GetClipboardOwner.return_value = owner
                def process(handle, pid):
                    pid._obj.value = handle
                self.capture.user32.GetWindowThreadProcessId.side_effect = process
                clock.return_value = 10
                self.capture.start(wait_for_modifiers=True, search_popup=456)
                clock.return_value = 10.1
                self.capture.poll()
                opened.assert_called_once_with()
                self.capture.user32.GetForegroundWindow.return_value = 456
                self.capture.user32.GetClipboardSequenceNumber.return_value = 11
                self.capture.poll()
                self.assertEqual(self.values, expected)
                self.assertEqual(clipboard.return_value.setMimeData.called, bool(expected))
