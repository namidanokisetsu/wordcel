from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from PyQt6.QtCore import QPoint, QRect, QSettings

from hover_anchor import hover_anchor


class HoverAnchorTests(unittest.TestCase):
    def test_monitor_fallback_and_profile_placement_preferences(self):
        with TemporaryDirectory() as tmp, patch("hover_anchor.QGuiApplication") as app, patch("hover_anchor.QCursor") as cursor:
            cursor.pos.return_value = QPoint(-1650, 40)
            app.screenAt.return_value = None
            screen = app.primaryScreen.return_value
            screen.geometry.return_value = QRect(-1920, -180, 1280, 720)
            screen.availableGeometry.return_value = QRect(-1920, -160, 1280, 700)
            screen.devicePixelRatio.return_value = 1.5
            settings = QSettings(str(Path(tmp) / "settings.ini"), QSettings.Format.IniFormat)
            bounds = [-1680, 25, 40, 100]
            self.assertEqual(hover_anchor(settings, "ja", True, bounds), dict(point=[-1650, 40],
                area=[-1920, -160, 1280, 700], origin=[-1920, -180], scale=1.5, vertical=True,
                preference="more_room", expand_down=False, source=None))
            for key, value in (("vertical_popup_sides", False), ("avoid_source_text", True),
                               ("horizontal_popup_position", "below"), ("popup_expansion", "down")):
                settings.setValue("profiles/ja/" + key, value)
            result = hover_anchor(settings, "ja", True, bounds)
            self.assertEqual((result["vertical"], result["source"], result["preference"], result["expand_down"]),
                             (False, bounds, "below", True))
            self.assertIsNone(hover_anchor(settings, "ja", True, [0, 0, 0, 1])["source"])
