"""Drive the reference QuickLookupWindow with disposable settings and imported packs."""
import argparse
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from time import perf_counter

from PyQt6.QtCore import QSettings, Qt
from PyQt6.QtGui import QTextCursor
from PyQt6.QtTest import QTest
from PyQt6.QtWidgets import QApplication

from wordcel.dictionary.search import SearchEngine
from wordcel.gui.application_style import configure_application
from wordcel.gui.quick_lookup import QuickLookupWindow
from wordcel.gui.unified_ocr import _lookup_hit
from wordcel.ocr.context import ContextHit

WORDS = ("kitap", "run", "race")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("library", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--screens", action="store_true")
    parser.add_argument("--wait", action="store_true")
    args = parser.parse_args()
    app = QApplication([])
    configure_application(app)
    with TemporaryDirectory() as tmp:
        settings = QSettings(str(Path(tmp) / "settings.ini"), QSettings.Format.IniFormat)
        settings.setValue("profiles_version", 1)
        settings.setValue("profile", "tr")
        for language in ("tr", "ja", "ar"):
            prefix = f"profiles/{language}/"
            for key, value in {"target": "en", "audio_autoplay_mode": "off", "snap_scrolling": False,
                               "buttons/copy": False, "headword_furigana": language == "ja", "pinned_grammar": language == "tr"}.items():
                settings.setValue(prefix + key, value)
        window = QuickLookupWindow(args.library, settings=settings)
        traces, cases = [], {}

        def capture(case):
            app.processEvents()
            window.grab().save(str(args.output / f"qt-{case}.png"))
            doc = window.browser.document()
            heading = next((b for b in window._headword_blocks if b.isValid()), doc.begin())
            cursor = QTextCursor(heading)
            pos = window.browser.cursorRect(cursor).topLeft()
            origin = window.browser.viewport().mapTo(window, pos)
            cases[case] = dict(client=[window.width(), window.height()], heading=[origin.x(), origin.y()],
                               text=window.browser.toPlainText(), dpi=window.logicalDpiX(),
                               dpr=window.devicePixelRatioF(), font=window.browser.font().family(),
                               entries=[dict(id=e.id, source=e.source, term=e.term, reading=e.reading)
                                        for e in window._result.entries], source=window._result.source,
                               target=window._result.target)

        def search(word):
            window.search.setText(word)
            start = perf_counter()
            QTest.keyClick(window.search, Qt.Key.Key_Return)
            while not (window._result and window._result.text == word and window._document_revision == window.revision
                       and window._paint_revision == window.revision):
                app.processEvents()
                if perf_counter() - start > 10:
                    raise TimeoutError((word, window.revision, window._document_revision, window._paint_revision,
                                        window.status.text(), window.browser.toPlainText()))
            return (perf_counter() - start) * 1000

        try:
            # Keep desktop activity outside the harness from dismissing a timed search.
            window.open_search(passive=True)
            window.resize(480, 340)
            if not QTest.qWaitForWindowExposed(window, 5000):
                raise RuntimeError("Qt window did not appear")
            app.processEvents()
            window.repaint()
            print(json.dumps({"ready": perf_counter()}), flush=True)
            if args.wait:
                sys.stdin.readline()
            for cycle in range(args.rounds + 1):
                for word in WORDS:
                    elapsed = search(word)
                    if cycle:
                        traces.append([word, elapsed])
            if args.screens:
                for word in (*WORDS, "yazmak", "zzzzzz"):
                    search(word)
                    capture(word)
                window.set_mode("ar")
                search("كِتَاب")
                capture("arabic")
                window.set_mode("ja")
                engine = SearchEngine(args.library)
                try:
                    raw = "前日本へ"
                    entry, hit = _lookup_hit(engine, ContextHit(raw[1:], raw, 1, 2, "ja", True), "ja", False)
                    window.show_entries(entry.entries, raw[hit.start:hit.end], peek=True, kanji=entry.kanji, vertical=True)
                    capture("hover")
                    window.pin.click()
                    capture("pinned")
                finally:
                    engine.close()
            print(json.dumps(dict(samples=traces, cases=cases)), flush=True)
        finally:
            window.shutdown()
            window.worker._thread.join(timeout=3)
            window.hide()


if __name__ == "__main__":
    main()
