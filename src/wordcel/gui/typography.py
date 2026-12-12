"""Bundled fonts and explicit language fallbacks for shared text metrics."""
from functools import lru_cache
import logging
from pathlib import Path
import sys
from PyQt6.QtGui import QFont, QFontDatabase


@lru_cache(maxsize=1)
def register_fonts():
    root = Path(__file__).resolve().parents[1] / "resources" / "fonts"
    for name in ("NotoSans.ttf", "NotoSans-Italic.ttf", "NotoSansJP.ttf", "NotoNaskhArabic.ttf"):
        if QFontDatabase.addApplicationFont(str(root / name)) < 0:
            logging.getLogger(__name__).warning("Could not load bundled font %s", name)


def bundled_family(language):
    return {"ar": "Noto Naskh Arabic", "ja": "Noto Sans JP"}.get(language, "Noto Sans")


def document_families(language):
    register_fonts()
    if language == "ar":
        candidates = ("Noto Sans", "Segoe UI", "Arial")
    elif language == "ja":
        candidates = (("Yu Gothic UI", "Meiryo", "Noto Sans CJK JP", "Noto Sans JP") if sys.platform == "win32"
                      else ("Hiragino Sans", "Hiragino Kaku Gothic ProN", "Noto Sans CJK JP", "Noto Sans JP")
                      if sys.platform == "darwin" else ("Noto Sans CJK JP", "Noto Sans JP", "IPAexGothic"))
    else:
        system = {"win32": "Segoe UI", "darwin": "Helvetica Neue"}.get(sys.platform, "DejaVu Sans")
        candidates = ("Noto Sans JP", system)
    candidates = (bundled_family(language), *candidates)
    available = set(QFontDatabase.families())
    return tuple(dict.fromkeys(family for family in candidates if family in available))


def default_family(language):
    families = document_families(language)
    return families[0] if families else QFont().family()


def document_font(family, size, language):
    font = QFont()
    if family or language == "ar":
        families = (family, *document_families(language))
        if language == "ar" and family in ("", "Noto Naskh Arabic"):
            # Naskh includes serif Latin glyphs; use Sans for Latin and fall back for Arabic.
            families = ("Noto Sans", *families)
        font.setFamilies(list(dict.fromkeys(filter(None, families))))
    font.setPixelSize(size)
    font.setStyleStrategy(QFont.StyleStrategy.PreferAntialias | QFont.StyleStrategy.PreferOutline)
    font.setHintingPreference(QFont.HintingPreference.PreferNoHinting)
    return font
