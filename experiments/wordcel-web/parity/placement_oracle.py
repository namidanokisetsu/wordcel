"""JSON-compatible adapter for the pinned QuickLookupWindow placement function."""
from PyQt6.QtCore import QPoint, QRect, QSize
from wordcel.gui.popup_style import expanded_geometry, lookup_geometry


def place(point: list[int], size: list[int], expanded: list[int], area: list[int],
          preference: str, vertical: bool, down: bool, source: list[int]) -> list[int]:
    if len(point) != 2 or len(size) != 2 or len(expanded) != 2 or len(area) != 4 or len(source) not in (0, 4):
        raise ValueError("Invalid geometry")
    numbers = [*point, *size, *expanded, *area, *source]
    if any(n < -2**31 or n >= 2**31 for n in numbers) or min(*size, *expanded) < 1:
        raise ValueError("Invalid geometry")
    for x, y, w, h in (area, *([source] if source else [])):
        if min(w, h) < 1 or x + w - 1 >= 2**31 or y + h - 1 >= 2**31:
            raise ValueError("Invalid geometry")
    anchor, screen = QPoint(*point), QRect(*area)
    bounds = QRect(*source) if source else None
    rect = lookup_geometry(anchor, QSize(*size), QSize(*expanded), screen,
                           preference, vertical, expand_down=down,
                           source_bounds=bounds)
    pinned = expanded_geometry(rect, QSize(*expanded), screen, anchor, vertical,
                               expand_down=down, source_bounds=bounds)
    compact = expanded_geometry(pinned, QSize(*size), screen, anchor, vertical,
                                expand_down=down, source_bounds=bounds)
    return [*rect.getRect(), *pinned.getRect(), *compact.getRect()]
