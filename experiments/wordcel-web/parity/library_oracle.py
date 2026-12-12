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
        elif kind == "search":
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
            result = asdict(engine.search(request["text"], foreign=request["foreign"],
                pair=(request["foreign"], request["partner"]), source=request.get("source") or "auto",
                exact_only=request["exact_only"], max_lookup_length=request["max_length"], romaji=request["romaji"],
                morphology=morphology, context=tuple(request["context"]) if request.get("context") else None))
            for key in ("translation", "translation_model"):
                assert not result.pop(key)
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
