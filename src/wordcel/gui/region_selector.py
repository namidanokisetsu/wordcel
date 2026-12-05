from PyQt6.QtCore import QEventLoop, QRect, QRectF, Qt
from PyQt6.QtGui import QColor, QCursor, QGuiApplication, QPainter, QPen, QRegion
from PyQt6.QtWidgets import QDialog


def crop_screen_image(image, region, screen_size):
    sx, sy = image.width() / screen_size.width(), image.height() / screen_size.height()
    left, top = round(region.x() * sx), round(region.y() * sy)
    right, bottom = round((region.x() + region.width()) * sx), round((region.y() + region.height()) * sy)
    return image.copy(left, top, right - left, bottom - top)


class RegionSelector(QDialog):
    """One frozen overlay per display, with a drag anchored to its starting display."""

    def __init__(self, screen, snapshot, finish):
        super().__init__()
        self.snapshot, self.finish = snapshot, finish
        self.origin = None
        self.selection = QRect()
        self.setWindowFlags(Qt.WindowType.FramelessWindowHint |
                            Qt.WindowType.WindowStaysOnTopHint | Qt.WindowType.Tool)
        self.setGeometry(screen.geometry())
        self.setCursor(Qt.CursorShape.CrossCursor)
        self.setAttribute(Qt.WidgetAttribute.WA_OpaquePaintEvent)

    def paintEvent(self, event):
        painter = QPainter(self)
        painter.drawPixmap(self.rect(), self.snapshot)
        painter.save()
        painter.setClipRegion(QRegion(self.rect()).subtracted(QRegion(self.selection)))
        painter.fillRect(self.rect(), QColor(0, 0, 0, 100))
        painter.restore()
        if not self.selection.isEmpty():
            painter.setPen(QPen(QColor("white"), 0))
            painter.drawRect(self.selection.adjusted(0, 0, -1, -1))

    def mousePressEvent(self, event):
        if event.button() == Qt.MouseButton.RightButton:
            self.finish(None)
        elif event.button() == Qt.MouseButton.LeftButton:
            self.origin = event.position()

    def mouseMoveEvent(self, event):
        if self.origin is None:
            return
        selection = QRectF(self.origin, event.position()).normalized().toAlignedRect().intersected(self.rect())
        if selection != self.selection:
            dirty = self.selection.united(selection).adjusted(-1, -1, 1, 1)
            self.selection = selection
            self.update(dirty)

    def mouseReleaseEvent(self, event):
        if event.button() != Qt.MouseButton.LeftButton or self.origin is None:
            return
        self.mouseMoveEvent(event)
        self.origin = None
        if self.selection.width() < 2 or self.selection.height() < 2:
            dirty = self.selection.adjusted(-1, -1, 1, 1)
            self.selection = QRect()
            self.update(dirty)
            return
        self.finish(self.selected())

    def selected(self):
        return self.selection.translated(self.geometry().topLeft())

    def keyPressEvent(self, event):
        if event.key() == Qt.Key.Key_Escape:
            self.finish(None)
        else:
            event.ignore()

    def closeEvent(self, event):
        self.finish(None)
        event.accept()

    @classmethod
    def get_region(cls):
        loop = QEventLoop()
        result = None
        finished = False

        def finish(selection):
            nonlocal result, finished
            if not finished:
                result, finished = selection, True
                loop.quit()

        # Capture every display before showing any overlay.
        captures = [(screen, screen.grabWindow(0)) for screen in QGuiApplication.screens()]
        if not captures or any(pixmap.isNull() for _, pixmap in captures):
            raise RuntimeError("Screen capture is unavailable. Check screen recording permissions.")
        overlays = [cls(screen, pixmap, finish) for screen, pixmap in captures]
        app = QGuiApplication.instance()

        def cancel(*_):
            finish(None)

        app.screenAdded.connect(cancel)
        app.screenRemoved.connect(cancel)
        app.aboutToQuit.connect(cancel)
        for screen, _ in captures:
            screen.geometryChanged.connect(cancel)
            screen.logicalDotsPerInchChanged.connect(cancel)
        try:
            for overlay in overlays:
                overlay.show()
            active = next((overlay for overlay in overlays if overlay.geometry().contains(QCursor.pos())), overlays[0])
            active.raise_()
            active.activateWindow()
            if not finished:
                loop.exec()
            return result
        finally:
            app.screenAdded.disconnect(cancel)
            app.screenRemoved.disconnect(cancel)
            app.aboutToQuit.disconnect(cancel)
            for screen, _ in captures:
                try:
                    screen.geometryChanged.disconnect(cancel)
                    screen.logicalDotsPerInchChanged.disconnect(cancel)
                except RuntimeError:
                    pass  # Qt may have already deleted a removed display.
            for overlay in overlays:
                overlay.hide()
                overlay.deleteLater()


class TextRegionSelector(RegionSelector):
    def selected(self):
        return crop_screen_image(self.snapshot.toImage(), self.selection, self.size())

    @classmethod
    def get_image(cls):
        return cls.get_region()
