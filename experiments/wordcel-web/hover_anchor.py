"""Snapshot the reference popup's screen and source coordinates at lookup time."""
from PyQt6.QtGui import QCursor, QGuiApplication


def hover_anchor(settings, profile, vertical=False, source_bounds=None):
    point = QCursor.pos()
    screen = QGuiApplication.screenAt(point) or QGuiApplication.primaryScreen()
    if screen is None:
        return None
    work = screen.availableGeometry()
    geometry = screen.geometry()
    prefix = f"profiles/{profile}/"
    vertical = bool(vertical and settings.value(prefix + "vertical_popup_sides", True, bool))
    if not (source_bounds and len(source_bounds) == 4 and min(source_bounds[2:]) > 0
            and settings.value(prefix + "avoid_source_text", False, bool)):
        source_bounds = None
    key = "vertical_popup_position" if vertical else "horizontal_popup_position"
    return {
        "point": [point.x(), point.y()],
        "area": list(work.getRect()),
        "origin": [geometry.x(), geometry.y()],
        "scale": screen.devicePixelRatio(),
        "preference": settings.value(prefix + key, "more_room"),
        "vertical": vertical,
        "expand_down": settings.value(prefix + "popup_expansion") == "down",
        "source": source_bounds,
    }
