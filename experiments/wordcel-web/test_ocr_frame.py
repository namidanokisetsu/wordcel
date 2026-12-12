from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from test_standalone_library import compare


def box(x, y, w, h):
    return dict(center_x=x, center_y=y, width=w, height=h)


class OCRFrameTests(unittest.TestCase):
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
