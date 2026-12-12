from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import os
from unittest.mock import patch

from test_standalone_library import compare
from fixtures import create_library, term, PACKS


def box(x, y, w, h):
    return dict(center_x=x, center_y=y, width=w, height=h)


class OCRFrameTests(unittest.TestCase):
    def test_passage_order_and_frozen_region(self):
        def block(text, x, y, vertical=False, lines=()):
            return dict(full_text=text, words=[], box=box(x,y,.2,.1), is_vertical=vertical, source_lines=lines)

        cases = [[block("左",.1,.2,True), block("右",.8,.5,True)],
                 [block("last",.5,.9), block("a\n\nb",.1,.2), block(" \t",.1,.1)],
                 [block("右左",.1,.1,True,["右","左"]),block("end\r\n",.5,.8)]]
        requests = [dict(kind="passage", paragraphs=p) for p in cases]
        requests.extend(dict(kind="crop", pixels=[width,width//2], drag=dict(size=[200,100],start=a,end=b))
                        for width in [200,250,300,400]
                        for a,b in [([100,60],[20,10]),([80,70],[-50,20]),([1.5,2.25],[203,110]),
                                    ([3,1],[9,5]),([70,20],[71,82]),([2,4],[2,4])])
        with TemporaryDirectory() as temp:
            for request, expected, actual in compare(Path(temp), requests):
                self.assertEqual(expected, actual, request)

    def test_phrase_lookup_from_either_word(self):
        phrases = ["yüzde on", "yüzde on iki", "yer", "işaret", "yer işaretleri",
                   "dalga geçmek", "geçmek", "dalga", "rahat bir nefes", "rahat bir nefes almak"]
        rows = [term(t, [t]) for t in phrases] + [term("işaretleri", [["işaret", ["plural"]]])]
        packs = [*PACKS, ("Phrases", "tr", "en", rows), ("English", "en", "ja", [term("in time", ["soon"])])]
        requests = []
        for language, text in [("tr","yüzde on iki arttı"), ("tr","yer işaretleri"), ("tr","yer.\nişaretleri"),
                               ("tr","dalga geçiyordu"), ("tr","rahat bir nefes\naldım"), ("en","in\ntime"),
                               ("en","in time"), ("ja","前日本へ")]:
            for offset, c in enumerate(text):
                if offset and text[offset-1].isalpha() and language != "ja":
                    continue
                for limit in [8, 25]:
                    requests.append(dict(kind="pointed", language=language, text=text, offset=offset, limit=limit,
                                         morphology=language=="tr" and bool(os.getenv("WORDCEL_TURKISH_COUNTS")),
                                         vertical=language=="ja"))
        with TemporaryDirectory() as temp:
            with patch("fixtures.PACKS", packs):
                create_library(Path(temp))
            for request, expected, actual in compare(Path(temp), requests):
                with self.subTest(request=request):
                    self.assertEqual(expected, actual)

    def test_points_against_recognized_source(self):
        requests = []
        for language, text, words in [
                ("ja", "前 𠀋が本。", [("前", None), ("𠀋が", 2), ("本", None)]),
                ("th", "กี่บาท", [("กี่", 0), ("บา", 3), ("ท", 5)]),
                ("tr", "bir … “İz,” İz", [("bir", 0), ("“İz,”", None), ("İz", 12)]),
                ("ar", "عَرَبِي كتاب", [("كتاب", -1), ("عَرَبِي", None), ("كتاب", None)]),
                ("en", "one one two", [("one", 4), ("one", 0), ("two", None)]),
                ("ja", "日日", [("日", None), ("𠀋", 10), ("日", None)])]:
            for vertical in [True, False]:
                for distance in [0.125, 0.27, 0.35]:
                    def bounds(i):
                        along = 0.2 + i * distance
                        return box(0.5, along, 0.1, 0.25) if vertical else box(along, 0.5, 0.25, 0.1)
                    paragraph = dict(full_text=text, is_vertical=vertical, box=box(0.5, 0.5, 1, 1),
                                     words=[dict(text=w, source_start=s, box=bounds(i)) for i, (w, s) in enumerate(words)])
                    points = [(n / 160, 0.5) for n in range(161)] + [(0.01, 0.01)]
                    if vertical:
                        points = [(y, x) for x, y in points]
                    requests.append(dict(kind="frame", language=language, paragraphs=[paragraph], points=points))
        with TemporaryDirectory() as temp:
            for request, expected, actual in compare(Path(temp), requests):
                with self.subTest(language=request["language"], paragraph=request["paragraphs"][0]):
                    self.assertEqual(expected, actual)
