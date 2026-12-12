import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from test_standalone_library import compare
from fixtures import create_library, term


@unittest.skipUnless(os.environ.get("WORDCEL_TURKISH_COUNTS"), "requires a build with the compiled Turkish graph")
class TurkishGraphTests(unittest.TestCase):
    def test_context_and_morphology_through_search(self):
        words = ["kitap", "yazmak", "yaz", "Sıtkı", "etmek", "et", "pervane", "kırk", "kırklar",
                 "gelmek", "dalga geçmek", "Selin", "sel", "beklemek"]
        rows = [term(word, [word]) for word in words]
        rows.append(term("kırk", [["kırkmak", ["imperative"]]]))
        cases = [("Bu kitabımızdan.", "kitabımızdan"), ("𠀋 Merhaba Selin", "Selin"), ("bir et!", "et"),
                 ("Yardım et!", "et"), ("Beni bekler misin?", "bekler"), ("Bir yaz!", "yaz"),
                 ("Kırkların ceminde", "Kırkların"), ("Sıtkıʼnın kedisi", "Sıtkıʼnın"),
                 ("dalga geçiyordu", "dalga geçiyordu"), ("cevrimizi", "cevrimizi"), ("qzz", "qzz")]
        with TemporaryDirectory() as temp:
            directory = Path(temp)
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows)]):
                create_library(directory)
            requests = [dict(kind="search", foreign="tr", partner="en", text=word, exact_only=False,
                             romaji=False, max_length=25, morphology=True, source=source,
                             context=(line, line.index(word), line.index(word) + len(word)))
                        for line, word in cases for source in (None, "tr")]
            requests.append(dict(requests[0], context=("başka", 0, 5)))
            for request, expected, actual in compare(directory, requests):
                with self.subTest(request=request):
                    self.assertEqual(expected, actual)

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
