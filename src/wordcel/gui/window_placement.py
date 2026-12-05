"""Place explicitly opened menus and dialogs in the display's usable area."""
from PyQt6.QtCore import QRect, QSize
from PyQt6.QtGui import QCursor
from PyQt6.QtWidgets import QApplication


def fit_in_area(rect, area):
    width = min(rect.width(), area.width())
    height = min(rect.height(), area.height())
    x = max(area.left(), min(rect.left(), area.right() + 1 - width))
    y = max(area.top(), min(rect.top(), area.bottom() + 1 - height))
    return QRect(x, y, width, height)


def menu_geometry(anchor, size, area):
    below = max(0, area.bottom() - anchor.bottom())
    above = max(0, anchor.top() - area.top())
    top = anchor.bottom() + 1 if size.height() <= below or below >= above else anchor.top() - size.height()
    return fit_in_area(QRect(anchor.left(), top, size.width(), size.height()), area)


def popup_menu(menu, anchor):
    screen = QApplication.screenAt(anchor.center()) or QApplication.primaryScreen()
    if screen is None:
        menu.popup(anchor.bottomLeft())
        return
    area = screen.availableGeometry()
    menu.setMaximumWidth(area.width())
    menu.popup(menu_geometry(anchor, menu.sizeHint(), area).topLeft())


def present_dialog(dialog, *, first_open=False):
    from wordcel.utils.window_focus import focus_dialog

    if dialog.isMinimized():
        dialog.showNormal()
    current = dialog.frameGeometry()
    screen = QApplication.screenAt(current.center()) if dialog.isVisible() else None
    screen = screen or QApplication.screenAt(QCursor.pos()) or QApplication.primaryScreen()
    if screen is not None:
        area = screen.availableGeometry()
        dialog.winId()
        margins = dialog.windowHandle().frameMargins()
        frame_size = QSize(margins.left() + margins.right(), margins.top() + margins.bottom())
        rect = QRect(dialog.frameGeometry().topLeft(), dialog.size() + frame_size)
        if first_open or not rect.intersects(area):
            rect.moveCenter(area.center())
        target = fit_in_area(rect, area)
        if target != rect or first_open or dialog.frameGeometry().topLeft() != target.topLeft():
            dialog.resize((target.size() - frame_size).expandedTo(QSize(1, 1)))
            dialog.move(target.topLeft())
    dialog.showNormal()
    focus_dialog(dialog)
