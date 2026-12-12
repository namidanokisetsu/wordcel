"""Replay library operations from the Rust protocol against the pinned checkout."""
from contextlib import closing
from dataclasses import asdict
import json
import os
from pathlib import Path
import sys

from wordcel.dictionary import library
from wordcel.dictionary.search import SearchEngine
from wordcel.language.profiles import get_profile
from wordcel.language.romaji import kana_candidates


assert Path(library.__file__).resolve().is_relative_to(Path(os.environ["PYTHONPATH"]).resolve())
with closing(SearchEngine(sys.argv[1])) as engine:
    db = engine.library
    turkish = None
    for line in sys.stdin:
        request = json.loads(line)
        kind = request.pop("kind")
        if kind == "inventory":
            result = dict(errors=db.errors, packs=[
                dict(path=str(path), enabled=meta["enabled"], metadata={k: v for k, v in meta.items() if k != "enabled"})
                for path, meta, _ in db.packs])
        elif kind == "preferences":
            result = db.set_preferences(request["preferences"])
        elif kind == "anki_check":
            from wordcel.anki import AnkiClient, AnkiSettings
            duplicates = request["duplicates"]
            client = AnkiClient(AnkiSettings(enabled=True, endpoint=request["endpoint"], api_key=request["key"],
                deck=request["deck"], model=request["model"], fields=request["fields"],
                duplicate_action="allow" if request["allow"] else "prevent", duplicate_scope=duplicates["scope"],
                duplicate_decks=duplicates["decks"], check_all_models=duplicates["all_models"]))
            client.check(request["expression"])
            result = client._duplicate_options()
        elif kind == "anki_catalog":
            from wordcel.anki import AnkiClient, AnkiSettings
            client = AnkiClient(AnkiSettings(endpoint=request["endpoint"], api_key=request["key"]))
            if model := request.get("model"):
                from wordcel.anki import suggest_fields
                names = client.names("modelFieldNames", modelName=model)
                result = dict(model=model, fields=names, suggestions=list(suggest_fields(names).values()))
            else:
                decks, models = client.catalog()
                result = dict(decks=decks, models=models)
        elif kind == "anki":
            from wordcel.anki import note_values, sentence_readings
            entries = db.lookup(request.pop("text"), request.pop("language"))
            readings = sentence_readings(request["sentence"], entries, db if entries[0].language == "ja" else None)
            os.environ["QT_QPA_PLATFORM"]="offscreen"
            from PyQt6.QtWidgets import QApplication
            application = QApplication.instance() or QApplication([])
            from wordcel.gui.anki import _AnkiGlossConverter
            result = note_values(entries, **request, furigana=readings, converter=_AnkiGlossConverter())
            from wordcel.gui.kanji_panel import render_kanji_export
            result["kanji-details"] = render_kanji_export(db.kanji_info(entries[0].term), entries[0].term)
        elif kind == "translation":
            from io import BytesIO
            from threading import Event
            from wordcel.dictionary.translation import translation_passages
            from wordcel.dictionary.translation_stream import read_translation
            progress = []
            try:
                response = read_translation(BytesIO(request["stream"].encode()), Event(), progress.append)
            except RuntimeError as error:
                response = str(error)
            result = [list(translation_passages(request["text"], request["limit"])), progress, response]
        elif kind == "endpoint":
            from wordcel.dictionary.translation import local_endpoint
            try:
                result = local_endpoint(request["text"])
            except ValueError:
                result = None
        elif kind == "translate":
            from wordcel.dictionary.translation import LocalTranslator, TranslationSettings
            translator = LocalTranslator(sys.argv[1])
            translator.settings_override = TranslationSettings(provider="custom", endpoint=request["endpoint"],
                                                               stream=request["stream"], model="test").validated()
            result = translator.translate(request["text"], "ja", "en", on_text=lambda _: None)
        elif kind == "audio":
            from wordcel.audio.repository import AudioRepository
            with closing(AudioRepository()) as audio:
                audio.open(str(Path(sys.argv[1]) / "android.db"))
                clip = audio.load(1, request["text"], request["reading"], request["sources"],
                                  strict_sources=request["strict"])
                result = [audio.sources(), [clip.source, clip.filename, list(clip.data)] if clip else None]
        elif kind == "lookup":
            request["target_language"] = request.pop("target", None)
            result = [asdict(e) for e in db.lookup(**request)]
        elif kind == "turkish":
            if turkish is None:
                from collections import Counter
                from unittest.mock import patch
                from wordcel.language._zeyrek import TurkishAnalyzer
                from wordcel.language.turkish_ranking import read_counts
                counts = read_counts(Path(os.environ["WORDCEL_TURKISH_COUNTS"]))
                assert counts
                with patch.object(TurkishAnalyzer, "_load_family_counts", return_value=Counter(counts)):
                    turkish = TurkishAnalyzer()
            result = [asdict(r) for r in turkish.analyse(request["text"])]
        elif kind == "crop":
            from PyQt6.QtCore import QPointF, QRect, QRectF, QSize
            from PyQt6.QtGui import QImage
            from wordcel.gui.region_selector import crop_screen_image
            drag = request["drag"]
            size = QSize(*drag["size"])
            rect = QRectF(QPointF(*drag["start"]), QPointF(*drag["end"])).normalized().toAlignedRect()
            rect = rect.intersected(QRect(0, 0, *drag["size"]))
            result = None
            if rect.width() >= 2 and rect.height() >= 2:
                image = QImage(*request["pixels"], QImage.Format.Format_RGB32)
                for y in range(image.height()):
                    for x in range(image.width()):
                        image.setPixel(x, y, (x << 12) | y)
                crop = crop_screen_image(image, rect, size)
                pixel = crop.pixel(0, 0)
                result = [(pixel >> 12) & 4095, pixel & 4095, crop.width(), crop.height()]
        elif kind == "passage":
            from wordcel.ocr.interface import BoundingBox, Paragraph
            from wordcel.ocr.passage import passage_text
            result = passage_text([Paragraph(p["full_text"], [], BoundingBox(**p["box"]), p["is_vertical"],
                                             tuple(p.get("source_lines", []))) for p in request["paragraphs"]])
        elif kind == "frame":
            from wordcel.ocr.context import hit_paragraphs
            from wordcel.ocr.interface import BoundingBox, Paragraph, Word
            def bounds(value):
                return BoundingBox(**value) if value else None
            paragraphs = [Paragraph(p["full_text"], [Word(w["text"], w.get("separator", ""), bounds(w["box"]),
                            w.get("source_start")) for w in p["words"]], bounds(p["box"]), p["is_vertical"])
                          for p in request["paragraphs"]]
            hits = (hit_paragraphs(paragraphs, point, request["language"]) for point in request["points"])
            result = [asdict(hit) if hit else None for hit in hits]
        elif kind == "spans":
            result = get_profile(request["language"]).word_spans(request["text"])
        elif kind == "romaji":
            result = kana_candidates(request["text"])
        elif kind in {"search","pointed"}:
            morphology = request.get("morphology", False)
            if morphology and engine._turkish_analyzer is None:
                from collections import Counter
                from unittest.mock import patch
                from wordcel.language import _zeyrek, turkish_analyzer
                from wordcel.language.turkish_ranking import read_counts
                counts_file = os.environ.get("WORDCEL_TURKISH_COUNTS")
                if counts_file:
                    counts = read_counts(Path(counts_file))
                    assert counts
                    with patch.object(_zeyrek.TurkishAnalyzer, "_load_family_counts", return_value=Counter(counts)):
                        parser = _zeyrek.TurkishAnalyzer()
                else:
                    parser = _zeyrek.TurkishAnalyzer(rebuild_ranking=True)
                engine._turkish_analyzer = turkish_analyzer.TurkishAnalyzer()
                engine._turkish_analyzer.engine = parser
            if kind == "pointed":
                from wordcel.config.config import config
                from wordcel.ocr.context import ContextHit
                from wordcel.gui.unified_ocr import _lookup_hit as lookup_hit
                config.max_lookup_length = request["limit"]
                text, language, offset = request["text"], request["language"], request["offset"]
                policy = get_profile(language)
                span = next(((a,b) for a,b in policy.word_spans(text) if a <= offset < b), None)
                if span is None:
                    print("null")
                    continue
                a,b = span
                hit = ContextHit(text[a:] if policy.word_mode == "unspaced" else text[a:b], text, a,b,language,request["vertical"])
                found, hit = lookup_hit(engine, hit, language, morphology)
                result = asdict(found)
            else:
                result = asdict(engine.search(request["text"], foreign=request["foreign"],
                    pair=(request["foreign"], request["partner"]), source=request.get("source") or "auto",
                    exact_only=request["exact_only"], max_lookup_length=request["max_length"], romaji=request["romaji"],
                    morphology=morphology, context=tuple(request["context"]) if request.get("context") else None))
            for key in ("translation", "translation_model"):
                assert not result.pop(key)
            if kind == "pointed":
                result = [asdict(hit), result]
        elif kind == "reverse":
            result = [asdict(e) for e in db.reverse(**request)]
        elif kind == "suggest":
            result = db.suggest(**request)
        elif kind == "japanese":
            entries = engine._japanese(request["text"], request["max_length"], full_only=request["full_only"],
                                       prefer_spelling=request["prefer_spelling"])
            result = [[asdict(e) for e in entries], engine._matched_length]
        else:
            raise ValueError(kind)
        print(json.dumps(result))
