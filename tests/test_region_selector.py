import os
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from PyQt6.QtCore import QPointF, QRect, Qt
from PyQt6.QtGui import QPixmap
from PyQt6.QtWidgets import QApplication
from wordcel.gui.region_selector import RegionSelector


class RegionSelectorTests(unittest.TestCase):
    def test_geometry_stays_in_logical_coordinates_of_the_starting_display(self):
        app = QApplication.instance() or QApplication([])
        screen = SimpleNamespace(geometry=lambda: QRect(-200, 100, 200, 100))
        snapshot = QPixmap(300, 150)
        snapshot.setDevicePixelRatio(1.5)
        finished = Mock()
        selector = RegionSelector(screen, snapshot, finished)

        def event(x, y):
            return SimpleNamespace(position=lambda: QPointF(x, y), button=lambda: Qt.MouseButton.LeftButton)

        try:
            selector.mousePressEvent(event(100, 70))
            selector.mouseMoveEvent(event(-50, 20))
            self.assertEqual(selector.selection, QRect(0, 20, 100, 50))
            selector.mouseReleaseEvent(event(-50, 20))
            finished.assert_called_once_with(QRect(-200, 120, 100, 50))
        finally:
            selector.deleteLater()
            app.processEvents()
