import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from test_standalone_library import compare


@unittest.skipUnless(os.environ.get("WORDCEL_TURKISH_COUNTS"), "requires a build with the compiled Turkish graph")
class TurkishGraphTests(unittest.TestCase):
    def test_full_ranked_analyses(self):
        words = ["cevrimizi", "kırkların", "pervanelikte", "divanelikte", "Selin", "et", "bekler",
                 "kitaplığınızdakilerden", "Ankara’ya", "İstanbulʼda", "geldiğimde", "yapabilecekmişsiniz",
                 "kar", "kâr", "mu", "mü", "yaz", "yazar", "bana", "ağacı", "okutturdu", "mestanelikte"]
        if os.environ.get("WORDCEL_TURKISH_CORPUS") == "1":
            import zeyrek
            corpus = Path(zeyrek.__file__).parent / "resources/tr/first-10K"
            words += [s for s in corpus.read_text(encoding="utf-8").splitlines() if s[:1].isalpha() and len(s) <= 64]
        with TemporaryDirectory() as temp:
            requests = [dict(kind="turkish", text=t) for t in dict.fromkeys(words)]
            for request, expected, actual in compare(Path(temp), requests):
                with self.subTest(word=request["text"]):
                    self.assertEqual(expected, actual)
