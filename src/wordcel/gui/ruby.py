"""Inline ruby for Qt's rich-text browser, which has no native ruby layout."""
from urllib.parse import quote, unquote
from itertools import count
from functools import lru_cache
from html import escape
import math

from PyQt6.QtCore import QEvent, QMimeData, QObject, QPointF, QSizeF, Qt, QUrl
from PyQt6.QtGui import (QColor, QFont, QFontMetricsF, QTextCharFormat, QTextCursor,
                         QTextDocument, QTextFormat, QTextLayout, QTextLength, QTextObjectInterface)
from PyQt6.QtWidgets import QToolTip

from wordcel.config.config import config
from wordcel.dictionary.pitch import PITCH_DATA, PITCH_OBJECT, PITCH_PREFIX
from wordcel.gui.popup_style import surface_colors
from wordcel.gui.dictionary_browser import DictionaryBrowser


RUBY = QTextFormat.ObjectTypes.UserObject.value + 1
BASE = QTextFormat.Property.UserProperty.value + 1
READING = BASE + 1
KANJI = READING + 1
KANJI_GROUP = KANJI + 1
PREFIX = "wordcel-ruby:"
TAG_PREFIX = "wordcel-tag:"
GLYPH_PREFIX = "wordcel-glyph:"
GLYPH = QTextFormat.ObjectTypes.UserObject.value + 3
GLYPH_FONT = KANJI_GROUP + 1
ACTIVE_KANJI = GLYPH_FONT + 1
GLYPH_TOP_SPACE = ACTIVE_KANJI + 1
_ruby_ids = count()


@lru_cache(maxsize=1024)
def _reading_text(encoded):
    text = unquote(encoded)
    if not ("<" in text or "&" in text or any(char.isspace() for char in text)):
        return text
    document = QTextDocument()
    document.setHtml(text)
    return document.toPlainText()


def ruby_html(base, reading, color=None, *, kanji=(), kanji_group=None, web=False):
    if web:
        return f'<ruby>{base}<rt>{reading}</rt></ruby>'
    # Distinct anchors prevent Qt from merging adjacent identical readings.
    suffix = f'/{quote("".join(kanji), safe="")}' if kanji else ""
    if suffix and kanji_group is not None:
        suffix += f"/{kanji_group}"
    return (f'<a href="{PREFIX}{quote(reading, safe="")}#{next(_ruby_ids)}{suffix}" '
            f'style="color:{color or config.color_foreground};text-decoration:none">{base}</a>')


class RubyObject(QObject, QTextObjectInterface):
    @staticmethod
    def metrics(document, fmt):
        font = fmt.toCharFormat().font()
        # QTextDocument inherits the family without setting QFont's resolve bit.
        # QPainter otherwise keeps its previous family, even for the base kanji.
        font.setFamilies(font.families() or document.defaultFont().families())
        # QPainter resolves unset size bits against its previous (reading) font.
        # Make the document's resolved size explicit, including heading scaling.
        if font.pixelSize() > 0:
            font.setPixelSize(font.pixelSize())
        else:
            font.setPointSizeF(font.pointSizeF())
        small = QFont(font)
        scale = getattr(config, "furigana_scale", 50) / 100
        if font.pixelSize() > 0:
            small.setPixelSize(max(6, round(font.pixelSize() * scale)))
        else:
            small.setPointSizeF(max(4, font.pointSizeF() * scale))
        return font, small, QFontMetricsF(font), QFontMetricsF(small)

    def intrinsicSize(self, document, pos, fmt):
        _, _, base, reading = self.metrics(document, fmt)
        return QSizeF(max(base.horizontalAdvance(fmt.property(BASE)),
                          reading.horizontalAdvance(fmt.property(READING))),
                      -base.tightBoundingRect(fmt.property(BASE)).top()
                      + reading.tightBoundingRect(fmt.property(READING)).height() + 2)

    def drawObject(self, painter, rect, document, pos, fmt):
        font, small, base, reading = self.metrics(document, fmt)
        painter.save()
        painter.setFont(small)
        muted = QColor(surface_colors(config.color_background, config.color_foreground)["muted"])
        gray = round(.299 * muted.red() + .587 * muted.green() + .114 * muted.blue())
        painter.setPen(QColor(gray, gray, gray))
        text = fmt.property(READING)
        painter.drawText(QPointF(rect.x() + (rect.width() - reading.horizontalAdvance(text)) / 2,
                                 rect.bottom() + base.tightBoundingRect(fmt.property(BASE)).top()
                                 - 2 - reading.tightBoundingRect(text).bottom()), text)
        painter.setFont(font)
        painter.setPen(fmt.foreground().color())
        text = fmt.property(BASE)
        left = rect.x() + (rect.width() - base.horizontalAdvance(text)) / 2
        active = fmt.property(ACTIVE_KANJI)
        if active:
            layout = QTextLayout(text, font)
            accent = QTextCharFormat()
            accent.setForeground(QColor(config.color_highlight_word))
            formats, offset = [], 0
            for character in text:
                length = len(character.encode("utf-16-le")) // 2
                if character == active:
                    selection = QTextLayout.FormatRange()
                    selection.start, selection.length = offset, length
                    selection.format = accent
                    formats.append(selection)
                offset += length
            layout.setFormats(formats)
            layout.beginLayout()
            line = layout.createLine()
            layout.endLayout()
            layout.draw(painter, QPointF(left, rect.bottom() - line.ascent()))
        else:
            painter.drawText(QPointF(left, rect.bottom()), text)
        painter.restore()


class GlyphObject(QObject, QTextObjectInterface):
    @staticmethod
    def bounds(fmt):
        return QFontMetricsF(fmt.property(GLYPH_FONT)).tightBoundingRect(fmt.property(BASE))

    @staticmethod
    def text_ink_top(document, cell):
        if not cell.isValid():
            return 0
        block = cell.firstCursorPosition().block()
        end = cell.lastCursorPosition().position()
        while block.isValid() and block.position() <= end:
            document.documentLayout().blockBoundingRect(block)
            if block.text().strip() and block.layout().lineCount():
                ink = [run.rawFont().boundingRect(glyph).translated(position)
                       for run in block.layout().lineAt(0).glyphRuns()
                       for glyph, position in zip(run.glyphIndexes(), run.positions())]
                return max(0, min((rect.top() for rect in ink if not rect.isEmpty()), default=0))
            block = block.next()
        return 0

    def intrinsicSize(self, document, pos, fmt):
        size = self.bounds(fmt).size()
        size.setHeight(size.height() + (fmt.property(GLYPH_TOP_SPACE) or 0))
        return size

    def drawObject(self, painter, rect, document, pos, fmt):
        painter.save()
        painter.setFont(fmt.property(GLYPH_FONT))
        painter.setPen(fmt.foreground().color())
        top = rect.topLeft() + QPointF(0, fmt.property(GLYPH_TOP_SPACE) or 0)
        painter.drawText(top - self.bounds(fmt).topLeft(), fmt.property(BASE))
        painter.restore()


class RubyBrowser(DictionaryBrowser):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.document().setDocumentMargin(0)
        self._ruby_object = RubyObject(self)
        self._glyph_object = GlyphObject(self)
        self._pitch_object = None
        self._pressed_kanji = ""
        self.adaptive_glyphs = False
        self._glyphs = []
        self._fitting_glyphs = False
        self.document().documentLayout().registerHandler(RUBY, self._ruby_object)
        self.document().documentLayout().registerHandler(GLYPH, self._glyph_object)

    def viewportEvent(self, event):
        if event.type() == QEvent.Type.ToolTip:
            point = QPointF(event.pos().x() + self.horizontalScrollBar().value(),
                            event.pos().y() + self.verticalScrollBar().value())
            position = self.document().documentLayout().hitTest(point, Qt.HitTestAccuracy.ExactHit)
            tooltip = ""
            if position >= 0:
                cursor = QTextCursor(self.document())
                cursor.setPosition(position)
                cursor.movePosition(QTextCursor.MoveOperation.NextCharacter, QTextCursor.MoveMode.KeepAnchor)
                fmt = cursor.charFormat()
                if not fmt.isAnchor():
                    tooltip = fmt.toolTip()
            if tooltip:
                QToolTip.showText(event.globalPos(), "<p>" + escape(tooltip).replace("\n", "<br>") + "</p>", self.viewport())
            else:
                QToolTip.hideText()
            return True
        return super().viewportEvent(event)

    def setHtml(self, html, *, heading=None, selected=""):
        self._glyphs = []
        super().setHtml(html)
        document = self.document()
        runs, tags = [], []
        block = document.begin()
        while block.isValid():
            iterator = block.begin()
            while not iterator.atEnd():
                fragment = iterator.fragment()
                href = fragment.charFormat().anchorHref()
                if href.startswith((TAG_PREFIX, "frequency:")):
                    tags.append((fragment.position(), fragment.length(), href))
                if href.startswith((PREFIX, PITCH_PREFIX, GLYPH_PREFIX)):
                    start, end = fragment.position(), fragment.position() + fragment.length()
                    if runs and runs[-1][1] == start and runs[-1][2] == href:
                        runs[-1] = (runs[-1][0], end, href)
                    else:
                        runs.append((start, end, href))
                iterator += 1
            block = block.next()
        cursor = QTextCursor(document)
        cursor.beginEditBlock()
        try:
            for start, length, href in tags:
                cursor.setPosition(start)
                cursor.setPosition(start + length, QTextCursor.MoveMode.KeepAnchor)
                fmt = QTextCharFormat(cursor.charFormat())
                fmt.setAnchor(False)
                fmt.setAnchorHref("")
                fmt.setFontUnderline(False)
                fmt.setToolTip(unquote(href.partition(":")[2]))
                cursor.setCharFormat(fmt)
            for start, end, href in reversed(runs):
                cursor.setPosition(start)
                cursor.setPosition(end, QTextCursor.MoveMode.KeepAnchor)
                if href.startswith(PITCH_PREFIX):
                    from wordcel.dictionary.pitch import install_pitch_renderer, pitch_format, pitch_payload
                    payload = pitch_payload(href)
                    if payload is not None:
                        if self._pitch_object is None:
                            self._pitch_object = install_pitch_renderer(document, self)
                        cursor.insertText("\ufffc", pitch_format(cursor.charFormat(), payload))
                    continue
                fmt = QTextCharFormat(cursor.charFormat())
                if href.startswith(GLYPH_PREFIX):
                    font = fmt.font()
                    font.setFamilies(font.families() or document.defaultFont().families())
                    character, _, scheme = href[len(GLYPH_PREFIX):].partition("#")
                    fmt.setObjectType(GLYPH)
                    fmt.setProperty(BASE, unquote(character))
                    fmt.setProperty(GLYPH_FONT, font)
                    fmt.setFont(document.defaultFont())
                    fmt.setAnchorHref(f"{unquote(scheme)}:{character}")
                    cursor.insertText("\ufffc", fmt)
                    table = cursor.currentTable()
                    if table is not None:
                        cell = table.cellAt(cursor).format().toTableCellFormat()
                        width = self._glyph_object.bounds(fmt).width() + cell.leftPadding() + cell.rightPadding()
                        table_format = table.format()
                        table_format.setColumnWidthConstraints([
                            QTextLength(QTextLength.Type.FixedLength, width),
                            QTextLength(QTextLength.Type.VariableLength, 1)])
                        table.setFormat(table_format)
                    continue
                fmt.setAnchor(False)
                fmt.setAnchorHref("")
                fmt.setFontUnderline(False)
                fmt.setObjectType(RUBY)
                fmt.setProperty(BASE, cursor.selectedText())
                fmt.setProperty(READING, _reading_text(href[len(PREFIX):].partition("#")[0]))
                characters, _, group = href.partition("#")[2].partition("/")[2].partition("/")
                fmt.setProperty(KANJI, unquote(characters))
                fmt.setProperty(KANJI_GROUP, group)
                cursor.insertText("\ufffc", fmt)
        finally:
            cursor.endEditBlock()
        if heading is not None:
            cursor = QTextCursor(document)
            cursor.insertFragment(heading)
            cursor.insertBlock()
            block = document.begin()
            iterator = block.begin()
            while not iterator.atEnd():
                fragment = iterator.fragment()
                fmt = QTextCharFormat(fragment.charFormat())
                cursor.setPosition(fragment.position())
                cursor.setPosition(fragment.position() + fragment.length(), QTextCursor.MoveMode.KeepAnchor)
                if fmt.objectType() == RUBY:
                    fmt.setProperty(ACTIVE_KANJI, selected)
                    fmt.setForeground(QColor(config.color_foreground))
                    cursor.setCharFormat(fmt)
                elif fmt.anchorHref().startswith("headkanji:"):
                    active = unquote(fmt.anchorHref().rpartition(":")[2]) == selected
                    fmt.setFontUnderline(False)
                    fmt.setForeground(QColor(config.color_highlight_word if active else config.color_foreground))
                    cursor.setCharFormat(fmt)
                iterator += 1
        self._glyphs = []
        block = document.begin()
        while block.isValid():
            iterator = block.begin()
            while not iterator.atEnd():
                fragment = iterator.fragment()
                if fragment.charFormat().objectType() == GLYPH:
                    cursor = QTextCursor(document)
                    cursor.setPosition(fragment.position())
                    cursor.setPosition(fragment.position() + 1, QTextCursor.MoveMode.KeepAnchor)
                    self._glyphs.append((cursor, QFont(fragment.charFormat().property(GLYPH_FONT))))
                iterator += 1
            block = block.next()
        self.fit_glyphs()

    def resizeEvent(self, event):
        super().resizeEvent(event)
        self.fit_glyphs()

    def fit_glyphs(self):
        if not self._glyphs or self._fitting_glyphs or not self.document().isLayoutEnabled():
            return
        self._fitting_glyphs = True
        try:
            document = self.document()
            for cursor, original in self._glyphs:
                if not self.adaptive_glyphs:
                    break
                table = cursor.currentTable()
                if table is None:
                    continue
                top = document.documentLayout().frameBoundingRect(table).top()
                available_height = max(1, self.viewport().height() - top - QFontMetricsF(document.defaultFont()).height())
                cell = table.cellAt(cursor).format().toTableCellFormat()
                available_height = max(1, available_height - cell.topPadding() - cell.bottomPadding())
                padding = cell.leftPadding() + cell.rightPadding()
                available_width = max(1, self.viewport().width() / 2 - padding)
                fmt = QTextCharFormat(cursor.charFormat())
                bounds = QFontMetricsF(original).tightBoundingRect(fmt.property(BASE))
                scale = min(1.0, available_width / max(1, bounds.width()),
                            available_height / max(1, bounds.height()))
                font = QFont(original)
                font.setPixelSize(max(1, math.floor(original.pixelSize() * scale)))
                if font == fmt.property(GLYPH_FONT):
                    continue
                cursor.beginEditBlock()
                fmt.setProperty(GLYPH_FONT, font)
                cursor.setCharFormat(fmt)
                width = self._glyph_object.bounds(fmt).width() + padding
                table_format = table.format()
                table_format.setColumnWidthConstraints([
                    QTextLength(QTextLength.Type.FixedLength, width),
                    QTextLength(QTextLength.Type.VariableLength, 1)])
                table.setFormat(table_format)
                cursor.endEditBlock()
            updates = []
            for cursor, _ in self._glyphs:
                table = cursor.currentTable()
                if table is None:
                    continue
                cell = table.cellAt(cursor)
                text_cell = table.cellAt(cell.row(), cell.column() + 1)
                top = self._glyph_object.text_ink_top(document, text_cell)
                fmt = cursor.charFormat()
                if top != (fmt.property(GLYPH_TOP_SPACE) or 0):
                    fmt.setProperty(GLYPH_TOP_SPACE, top)
                    updates.append((cursor, fmt))
            if updates:
                edit = QTextCursor(document)
                edit.beginEditBlock()
                try:
                    for cursor, fmt in updates:
                        cursor.setCharFormat(fmt)
                finally:
                    edit.endEditBlock()
        finally:
            self._fitting_glyphs = False

    def _plain_selection(self, cursor):
        start, end = cursor.selectionStart(), cursor.selectionEnd()
        text = cursor.selectedText()
        replacements = []
        block = self.document().findBlock(start)
        while block.isValid() and block.position() < end:
            iterator = block.begin()
            while not iterator.atEnd():
                fragment = iterator.fragment()
                fmt = fragment.charFormat()
                if fmt.objectType() in (RUBY, PITCH_OBJECT, GLYPH):
                    for position in range(max(start, fragment.position()), min(end, fragment.position() + fragment.length())):
                        replacements.append((position - start, fmt.property(BASE)))
                iterator += 1
            block = block.next()
        # QTextCursor offsets count UTF-16 units, including astral kanji.
        encoded = text.encode("utf-16-le")
        for offset, base in reversed(replacements):
            encoded = encoded[:offset * 2] + base.encode("utf-16-le") + encoded[(offset + 1) * 2:]
        return encoded.decode("utf-16-le").translate({ord(char): "\n" for char in "\u2028\u2029\ufdd0\ufdd1"} | {0xa0: " "})

    def selected_text(self):
        return self._plain_selection(self.textCursor()).strip()

    def toPlainText(self):
        cursor = QTextCursor(self.document())
        cursor.select(QTextCursor.SelectionType.Document)
        return self._plain_selection(cursor)

    def createMimeDataFromSelection(self):
        if "\ufffc" not in self.textCursor().selectedText():
            return super().createMimeDataFromSelection()
        data = QMimeData()
        data.setText(self._plain_selection(self.textCursor()))
        return data

    def text_at(self, point):
        selected = self.textCursor()
        cursor = self.cursorForPosition(point)
        if selected.hasSelection() and selected.selectionStart() <= cursor.position() < selected.selectionEnd():
            return self.selected_text()
        # Exact hit-testing avoids mistaking whitespace beside ruby for a word.
        offset = QPointF(point.x() + self.horizontalScrollBar().value(),
                         point.y() + self.verticalScrollBar().value())
        position = self.document().documentLayout().hitTest(offset, Qt.HitTestAccuracy.ExactHit)
        if position >= 0:
            cursor.setPosition(position)
            cursor.movePosition(QTextCursor.MoveOperation.NextCharacter, QTextCursor.MoveMode.KeepAnchor)
            if cursor.charFormat().objectType() == PITCH_OBJECT:
                from wordcel.dictionary.pitch import pitch_payload
                payload = pitch_payload(PITCH_PREFIX + quote(cursor.charFormat().property(PITCH_DATA), safe=""))
                return payload["reading"] if payload else ""
            if cursor.charFormat().objectType() in (RUBY, GLYPH):
                return cursor.charFormat().property(BASE)
        return super().text_at(point)

    def lookup_selection(self):
        cursor = self.textCursor()
        if (self.selection_lookup and cursor.selectionEnd() - cursor.selectionStart() == 1
                and cursor.charFormat().objectType() == PITCH_OBJECT):
            from wordcel.dictionary.pitch import pitch_payload
            payload = pitch_payload(PITCH_PREFIX + quote(cursor.charFormat().property(PITCH_DATA), safe=""))
            if payload:
                self.word_selected.emit(payload["reading"])
                return
        super().lookup_selection()

    def _ruby_kanji_at(self, point):
        offset = QPointF(point.x() + self.horizontalScrollBar().value(),
                         point.y() + self.verticalScrollBar().value())
        position = self.document().documentLayout().hitTest(offset, Qt.HitTestAccuracy.ExactHit)
        if position < 0:
            return ""
        cursor = QTextCursor(self.document())
        for start in (position, position - 1):
            if start < 0:
                continue
            cursor.setPosition(start)
            cursor.movePosition(QTextCursor.MoveOperation.NextCharacter, QTextCursor.MoveMode.KeepAnchor)
            fmt = cursor.charFormat()
            if fmt.objectType() != RUBY or not fmt.property(KANJI):
                continue
            text = fmt.property(BASE)
            _, _, base, _ = self._ruby_object.metrics(self.document(), fmt)
            cursor.setPosition(start)
            block = cursor.block()
            line = block.layout().lineForTextPosition(start - block.position())
            baseline = (self.document().documentLayout().blockBoundingRect(block).top()
                        + line.y() + line.ascent() - self.verticalScrollBar().value())
            if not baseline + base.tightBoundingRect(text).top() <= point.y() <= baseline:
                continue
            width = self._ruby_object.intrinsicSize(self.document(), start, fmt).width()
            left = self.cursorRect(cursor).left() + (width - base.horizontalAdvance(text)) / 2
            for index, character in enumerate(text):
                right = left + base.horizontalAdvance(text[:index + 1])
                if left + base.horizontalAdvance(text[:index]) <= point.x() < right:
                    if character in fmt.property(KANJI):
                        group = fmt.property(KANJI_GROUP)
                        return f"{group}:{character}" if group else character
                    return ""
        return ""

    def anchorAt(self, point):
        character = self._ruby_kanji_at(point)
        return f'headkanji:{quote(character, safe="")}' if character else super().anchorAt(point)

    def mousePressEvent(self, event):
        self._pressed_kanji = self._ruby_kanji_at(event.position().toPoint())
        super().mousePressEvent(event)

    def mouseReleaseEvent(self, event):
        character = self._ruby_kanji_at(event.position().toPoint())
        clicked = (event.button() == Qt.MouseButton.LeftButton and character
                   and character == self._pressed_kanji and not self.textCursor().hasSelection())
        self._pressed_kanji = ""
        super().mouseReleaseEvent(event)
        if clicked:
            self.anchorClicked.emit(QUrl(f'headkanji:{quote(character, safe="")}'))
