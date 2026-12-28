import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import tomllib
import unittest
from unittest.mock import patch

from fixtures import READER, create_library, term


UPSTREAM = Path(__file__).parent / "vendor/zeyrek/src"
ORACLE = """
import json, sys, unicodedata
from zeyrek import MorphAnalyzer

analyzer = MorphAnalyzer(pure_python=True)
normalize = lambda text: unicodedata.normalize('NFC', text).replace('ʼ', "'")
for line in sys.stdin:
    request = json.loads(line)
    text = request['text']
    sentence, a, b = request.get('context', (text, 0, len(text)))
    prefix, word, suffix = map(normalize, (sentence[:a], sentence[a:b], sentence[b:]))
    start, end = len(prefix), len(prefix) + len(word)
    found = next(w for s in analyzer.analyze_sentences(prefix + word + suffix)
                 for w in s.words if (w.start, w.end) == (start, end))
    parses = []
    for parse in [found.best, *found.analyses]:
        value = parse._asdict()
        if parse.pos != 'Unk' and value not in parses:
            parses.append(value)
    print(json.dumps(parses))
"""


def run(command, requests, **kwargs):
    output = subprocess.run(command, input="".join(json.dumps(q) + "\n" for q in requests),
                            encoding="utf-8", check=True, stdout=subprocess.PIPE, **kwargs)
    return [json.loads(line) for line in output.stdout.splitlines()]


def context(sentence, word):
    start = sentence.index(word)
    return sentence, start, start + len(word)


def search(word, sentence=None, **options):
    request = dict(kind="search", foreign="tr", partner="en", text=word, exact_only=False,
                   romaji=False, max_length=25, morphology=True, source="tr")
    if sentence:
        request["context"] = context(sentence, word)
    return dict(request, **options)


class TurkishNativeTests(unittest.TestCase):
    def test_typed_suggestions_keep_exact_entries_and_recover_typos(self):
        words = ["kar", "kâr", "kış", "kara kış", "gözden düşmek", "merhaba", "zencefil", "kitap"]
        words += ["kar yağmak", "kar topu", "kar tanesi", "kar küremek", "kar fırtınası", "kar adam"]
        rows = [term(word, [word]) for word in words]
        rows.append(term("gözden düştü", [["gözden düşmek", ["past"]]]))
        rows.append(term("kitaplarımızdan", [["kitap", ["ablative"]]]))
        queries = ["kar", "kış", "gözden dü", "merhbaa", "zxncefxl", "kitaplarımızdan", "kitaplarimzdan"]
        with TemporaryDirectory() as temp:
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows)]):
                create_library(Path(temp))
            results = run([READER, "--library", temp],
                          [search(word, suggestions=True) for word in queries] +
                          [search("kar", suggestions=True, suggestion_limit=n) for n in (0, 2, 10)])

        self.assertEqual(results[0]["entries"][0]["term"], "kar")
        self.assertIn("kâr", results[0]["suggestions"])
        self.assertNotIn("kar", results[0]["suggestions"])
        self.assertIn("kara kış", results[1]["suggestions"])
        self.assertIn("gözden düşmek", results[2]["suggestions"])
        self.assertIn("merhaba", results[3]["suggestions"])
        self.assertIn("zencefil", results[4]["suggestions"])
        self.assertEqual(results[5]["entries"][0]["term"], "kitap")
        self.assertTrue(results[5]["entries"][0]["morphology"])
        self.assertIn("kitaplarımızdan", results[6]["suggestions"])
        self.assertEqual(len(results[0]["suggestions"]), 5)
        self.assertEqual([len(r["suggestions"]) for r in results[7:]], [0, 2, 8])
        self.assertEqual(results[8]["suggestions"], results[9]["suggestions"][:2])
        self.assertTrue(all(r["entries"][0]["term"] == "kar" for r in results[7:]))

    def test_phrase_suggestions_survive_typos_punctuation_and_extra_words(self):
        words = ["üç", "ses", "üç boyutlu", "üç boyutlu film", "kulak", "kulak vermek", "vermek",
                 "abdest almak", "almak", "gözden (veya gözünden) düşmek", "düşmek", "kitap",
                 "merhaba", "hiçbir", "şey", "bir", "birey", "her şey"]
        rows = [term(word, [word]) for word in words]
        for form, target in [("kulak veriyorum", "kulak vermek"), ("veriyorum", "vermek"),
                             ("alıyorum", "almak"), ("düştüm", "düşmek"), ("kitabı", "kitap")]:
            rows.append(term(form, [[target, ["inflected"]]]))
        cases = {
            "kulak vermk": ["kulak vermek"],
            "kulak veriyrum": ["kulak vermek"],
            "abdest alıyorum": ["abdest almak"],
            "abdest alıyrum": ["abdest almak"],
            "gözdne düştüm": ["gözden (veya gözünden) düşmek"],
            "üç boyutlu flim": ["üç boyutlu film"],
            "üç boyutlu ses": ["üç boyutlu", "ses"],
            "üç boyutlu, kitabı": ["üç boyutlu", "kitap"],
            "merhaba?": ["merhaba"],
            "hiçbirşey": ["hiçbir", "şey"],
            "birşey": ["bir", "şey"],
            "herşey": ["her şey"],
        }
        with TemporaryDirectory() as temp:
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows)]):
                create_library(Path(temp))
            results = run([READER, "--library", temp],
                          [search(text, suggestions=True, suggestion_limit=8) for text in cases])
        for (text, expected), result in zip(cases.items(), results):
            with self.subTest(text):
                listed = [entry["term"] for entry in result["entries"]] + result["suggestions"]
                self.assertEqual(listed[:len(expected)], expected)

    def test_idioms_are_suggested_whoever_they_are_about(self):
        words = ["ak", "akıl", "el", "gelmek", "gitmek", "çok", "aklına gelmek", "hoşuna gitmek",
                 "canı sıkılmak", "kendine gelmek", "sağlık",
                 "eline (veya elinize veya ellerinize) sağlık"]
        rows = [term(word, [word]) for word in words]
        for form, target in [("geldi", "gelmek"), ("geldim", "gelmek"), ("gitti", "gitmek"),
                             ("sıkılıyor", "sıkılmak"), ("hoşuna gitti", "hoşuna gitmek")]:
            rows.append(term(form, [[target, ["inflected"]]]))
        cases = {
            "aklıma geldi": ["aklına gelmek"],
            "hoşuma gitti": ["hoşuna gitmek"],
            "çok hoşuma gitti": ["hoşuna gitmek", "çok"],
            "canım sıkılıyor": ["canı sıkılmak"],
            "kendime geldim": ["kendine gelmek"],
            "ellerine sağlık": ["eline (veya elinize veya ellerinize) sağlık"],
        }
        with TemporaryDirectory() as temp:
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows)]):
                create_library(Path(temp))
            results = run([READER, "--library", temp],
                          [search(text, suggestions=True, suggestion_limit=8) for text in cases])
        for (text, expected), result in zip(cases.items(), results):
            with self.subTest(text):
                self.assertEqual(result["suggestions"][:len(expected)], expected)

    def test_verb_idioms_are_suggested_with_words_in_between(self):
        words = ["ak", "akıl", "gelmek", "göz", "göz yolu", "uyku", "girmek", "çok", "ev", "bir", "öğrenci",
                 "olmak", "bir olmak", "aklına gelmek", "gözüne girmek", "gözüne uyku girmemek",
                 "karıştırmak", "kafa", "kafa (veya kafasını) karıştırmak"]
        rows = [term(word, [word]) for word in words]
        for form, target in [("geldi", "gelmek"), ("gelmedi", "gelmek"), ("girmedi", "girmek"),
                             ("oldu", "olmak"), ("karıştırıyorsun", "karıştırmak")]:
            rows.append(term(form, [[target, ["inflected"]]]))
        cases = {
            "aklıma hiç gelmedi": ["aklına gelmek"],
            "aklıma bile hiç gelmedi": ["aklına gelmek"],
            "ev aklıma çok geldi": ["aklına gelmek", "ev", "çok"],
            "gözüme uyku girmedi": ["gözüne uyku girmemek"],
            "gözüme hiç uyku girmedi": ["gözüne uyku girmemek"],
            "gözüme girmedi": ["gözüne girmek"],
            "kafamı karıştırıyorsun": ["kafa (veya kafasını) karıştırmak"],
            "kafamı çok karıştırıyorsun": ["kafa (veya kafasını) karıştırmak"],
        }
        # Only verb phrases take other words between their parts, and not those with "olmak".
        apart = {"bir öğrenci oldu": "bir olmak", "göz çok yolu": "göz yolu"}
        with TemporaryDirectory() as temp:
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows)]):
                create_library(Path(temp))
            results = run([READER, "--library", temp],
                          [search(text, suggestions=True, suggestion_limit=8) for text in [*cases, *apart]])
        for (text, expected), result in zip(cases.items(), results):
            with self.subTest(text):
                self.assertEqual(result["suggestions"][:len(expected)], expected)
        for (text, phrase), result in zip(apart.items(), results[len(cases):]):
            with self.subTest(text):
                self.assertNotIn(phrase, result["suggestions"])

    def test_related_entries_are_common_phrases_and_derived_words(self):
        words = ["en", "enli", "ensizlik", "endişe", "enayi", "göz", "gözlükçü", "gözde",
                 "etmek", "ah etmek", "el etmek", "devam etmek"]
        # More rare phrases than one search reads, all shorter than the common one.
        words += [f"{a}{b}q etmek" for a in "bcdfghjklmnprstvyz" for b in "aeıioöuü"]
        rows = [term(word, [word]) for word in words]
        with TemporaryDirectory() as temp:
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows)]):
                create_library(Path(temp))
            etmek, en, göz, typed = run([READER, "--library", temp], [
                search(word, suggestions=True, suggestion_limit=10, nested=nested)
                for word, nested in [("etmek", True), ("en", True), ("göz", True), ("en", False)]])
        self.assertEqual(etmek["suggestions"][:3], ["devam etmek", "el etmek", "ah etmek"])
        self.assertCountEqual(en["suggestions"], ["enli", "ensizlik"])
        self.assertEqual(göz["suggestions"], ["gözlükçü"])
        self.assertIn("endişe", typed["suggestions"])

    def test_analysis_and_disambiguation_match_pinned_upstream(self):
        words = ["cevrimizi", "kırkların", "pervanelikte", "divanelikte", "kitabımızdan",
                 "kitaplığınızdakilerden", "Ankara’ya", "İstanbulʼda", "geldiğimde",
                 "yapabilecekmişsiniz", "kar", "kâr", "mu", "mü", "yaz", "yazar", "bana",
                 "ağacı", "okutturdu", "güzelliğinden", "bestecidir", "KİTAPÇIDIR",
                 "qzz", "görüyorum", "seninleyiz", "yiyekaldı", "tweetliyor"]
        cases = [("Bu onun kitabı.", "onun"), ("O her gün yazar.", "yazar"),
                 ("Bu yazar çok ünlü.", "yazar"), ("Dün Umut geldi.", "Umut"),
                 ("Dün umut geldi.", "umut"), ("Beni bekler misin?", "bekler"),
                 ("Bekler geldi.", "Bekler"), ("𠀋 Merhaba Selin", "Selin"),
                 ("Sıtkıʼnın kedisi", "Sıtkıʼnın"), ("Bu kitabımızdan.", "kitabımızdan"),
                 ("Artık bu ülkede en vasıfsız işe bile torpil yetmiyor.", "işe"),
                 ("Yarın gel. O elmayı yedi.", "yedi"),
                 ("Ali'nin evdeki kitaplarını okudum.", "kitaplarını")]
        requests = [dict(kind="turkish", text=word) for word in words]
        requests += [dict(kind="turkish", text=word, context=context(sentence, word))
                     for sentence, word in cases]
        text = "Yedi kişi elmayı yedi."
        requests += [dict(kind="turkish", text=text[a:a+4], context=(text, a, a+4))
                     for a in (0, text.rindex("yedi"))]
        with TemporaryDirectory() as temp:
            # The pinned source imports its distribution version even in pure Python mode.
            project = tomllib.loads((UPSTREAM.parent / "pyproject.toml").read_text(encoding="utf-8"))["project"]
            metadata = Path(temp) / f"zeyrek-{project['version']}.dist-info"
            metadata.mkdir()
            (metadata / "METADATA").write_text(f"Metadata-Version: 2.1\nName: zeyrek\nVersion: {project['version']}\n", encoding="utf-8")
            expected = run([sys.executable, "-S", "-c", ORACLE], requests,
                           env=dict(os.environ, PYTHONPATH=os.pathsep.join((temp, str(UPSTREAM.resolve())))))
            actual = run([READER, "--library", temp], requests + requests[-4:])
        for request, want, got in zip(requests, expected, actual[:len(requests)], strict=True):
            with self.subTest(request=request):
                self.assertEqual(want, got)
        self.assertEqual(actual[-4:], expected[-4:])

    def test_dictionary_search_and_pointed_lookup(self):
        words = ["kitap", "yazmak", "yaz", "bek", "beklemek", "beste", "besteci", "güzel",
                 "güzellik", "yedi", "yemek", "dalga geçmek", "geçmek", "dalga", "Selin", "umut", "Umut"]
        rows = [term(word, [word]) for word in words]
        rows += [term("bekler", [["bek", ["plural"]], ["beklemek", ["aorist"]]]),
                 term("bestecidir", [["beste", ["form"]], ["besteci", ["form"]]]),
                 term("güzelliğinden", [["güzel", ["form"]], ["güzellik", ["form"]]]),
                 term("yedi", [["yemek", ["past"]]]), term("umutla", [["umut", ["instrumental"]]])]
        with TemporaryDirectory() as temp:
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows)]):
                create_library(Path(temp))
            requests = [search("bekler", "Beni bekler misin?"), search("Bekler", "Bekler geldi."),
                        search("bekler", "Beni bekler misin?", morphology=False), search("bestecidir", "O bestecidir."),
                        search("Güzelliğinden", "Güzelliğinden bahsetti."), search("yedi", "O elmayı yedi."),
                        search("kitabımızdan", "Bu kitabımızdan."), search("yazdım", "Dün yazdım."),
                        search("dalga geçiyordu"), search("kitabımızdan", source=None),
                        search("kitabımızdan", context=("başka", 0, 5)), search("qzz"),
                        search("Umutla", "Dün Umutla konuştum."), search("umutla", "Dün umutla çalıştım.")]
            for sentence, word in [("Beni bekler misin?", "bekler"), ("Bekler geldi.", "Bekler"),
                                   ("Bu kitabımızdan.", "kitabımızdan"),
                                   ("dalga geçiyordu", "dalga"), ("dalga geçiyordu", "geçiyordu"),
                                   ("dalga\ngeçiyordu", "geçiyordu")]:
                requests.append(dict(kind="pointed", text=sentence, language="tr", offset=sentence.index(word),
                                     limit=25, morphology=True, vertical=False))
            results = run([READER, "--library", temp], requests)
        heads = lambda result: list(dict.fromkeys(e["term"] for e in result["entries"]))
        for index, expected in enumerate(["beklemek", "bek", "bek", "besteci", "güzellik", "yedi",
                                          "kitap", "yazmak", "dalga geçmek", "kitap"]):
            with self.subTest(request=requests[index]):
                self.assertEqual(heads(results[index])[0], expected)
        self.assertEqual(results[5]["entries"][0]["route"], "exact")
        self.assertEqual(results[0]["entries"][0]["route"], "form")
        self.assertIn("Aor", results[0]["entries"][0]["morphology"][0]["morphemes"])
        self.assertEqual(results[1]["entries"][0]["morphology"][0]["lemma"], "bek")
        self.assertEqual(results[2]["entries"][0]["morphology"], [])
        self.assertTrue(any("P3sg" in a["morphemes"] for a in results[4]["entries"][0]["morphology"]))
        self.assertTrue(any("P2sg" in a["morphemes"] for a in results[4]["entries"][0]["morphology"]))
        noun = results[6]["entries"][0]
        self.assertEqual(noun["route"], "morphology")
        self.assertIn("P1pl", noun["morphology"][0]["morphemes"])
        self.assertIn("-ımız (our)", noun["inflection"][0])
        self.assertIn("-dan (ablative)", noun["inflection"][0])
        self.assertEqual(results[10]["entries"], [])
        self.assertEqual(results[11]["analyses"], [])
        self.assertEqual(heads(results[12]), ["Umut", "umut"])
        self.assertEqual(heads(results[13]), ["umut", "Umut"])
        for (hit, result), expected in zip(results[14:], ["beklemek", "bek", "kitap", *["dalga geçmek"]*3], strict=True):
            self.assertEqual(heads(result)[0], expected)
            self.assertEqual(result["matched_length"], hit["end"] - hit["start"])
            if expected == "dalga geçmek":
                self.assertEqual(hit["start"], 0)
                self.assertEqual(hit["end"], len("dalga geçiyordu"))

    def test_isolated_forms_preserve_dictionary_order_and_recover_lemmas(self):
        words = ["bek", "beklemek", "beste", "besteci", "güzel", "güzellik", "oyun", "oyuncu"]
        rows = [term(word, [word]) for word in words]
        rows += [term("bekler", [["beklemek", ["aorist"]], ["bek", ["plural"]]]),
                 term("bestecidir", [["beste", ["form"]], ["besteci", ["form"]]]),
                 term("güzelliğinden", [["güzel", ["form"]]]),
                 term("oyuncuydu", [["oyun", ["form"]]])]
        cases = [("bekler", "bekler", ["beklemek", "bek"]),
                 ("Bekler!", "Bekler", ["beklemek", "bek"]),
                 ("Bekler. Sonra gitti.", "Bekler", ["beklemek", "bek"]),
                 ("Bekler geldi.", "Bekler", ["bek", "beklemek"]),
                 ("Beni bekler", "bekler", ["beklemek", "bek"]),
                 ("bestecidir", "bestecidir", ["beste", "besteci"]),
                 ("güzelliğinden", "güzelliğinden", ["güzellik", "güzel"]),
                 ("oyuncuydu", "oyuncuydu", ["oyuncu", "oyun"])]
        with TemporaryDirectory() as temp:
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows)]):
                create_library(Path(temp))
            requests = [search(word, sentence if sentence != word else None) for sentence, word, _ in cases]
            requests += [dict(kind="pointed", text=sentence, language="tr", offset=sentence.index(word),
                              limit=25, morphology=True, vertical=False) for sentence, word, _ in cases]
            results = run([READER, "--library", temp], requests)
        for i, (sentence, word, expected) in enumerate(cases):
            with self.subTest(sentence=sentence, word=word):
                for result in (results[i], results[len(cases) + i][1]):
                    self.assertEqual(list(dict.fromkeys(e["term"] for e in result["entries"])), expected)

    def test_lexical_derivations_recover_existing_dictionary_entries(self):
        words = ["güzel", "güzellik", "oyun", "oyuncu", "çocuk", "çocuklaşmak", "bilmek", "bildik", "bek", "beklemek", "kitap", "kitaplık"]
        rows = [term(word, [word]) for word in words]
        rows += [term("güzelliğinden", [["güzel", ["form"]]]),
                 term("oyuncuydu", [["oyun", ["form"]]]),
                 term("çocuklaşmış", [["çocuk", ["form"]]]),
                 term("bildiğinden", [["bilmek", ["form"]]]),
                 term("kitaplıklarımızdan", [["kitap", ["form"]]]),
                 term("kitaplıklarımızdan", ["exact surface"])]
        cases = [("Güzelliğinden bahsetti.", "Güzelliğinden", "güzellik"),
                 ("Güzelliklerimiz var.", "Güzelliklerimiz", "güzellik"),
                 ("O oyuncuydu.", "oyuncuydu", "oyuncu"),
                 ("Çocuklaşmış yine.", "Çocuklaşmış", "çocuklaşmak"),
                 ("Bildiğinden bahsetti.", "Bildiğinden", "bilmek"),
                 ("Kitaplıklarımızdan aldı.", "Kitaplıklarımızdan", "kitaplıklarımızdan")]
        with TemporaryDirectory() as temp:
            path = Path(temp)
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows),
                                         ("Other", "tr", "en", [term("güzellik", ["beauty"])])]):
                create_library(path)
            requests = [search(word, sentence) for sentence, word, _ in cases]
            requests += [dict(kind="pointed", text=sentence, language="tr", offset=sentence.index(word),
                              limit=25, morphology=True, vertical=False) for sentence, word, _ in cases]
            requests += [search("güzelliğinden", morphology=False)]
            results = run([READER, "--library", temp], requests)
        for i, (_, word, expected) in enumerate(cases):
            with self.subTest(word=word):
                self.assertEqual(results[i]["entries"][0]["term"], expected)
                hit, pointed = results[len(cases) + i]
                self.assertEqual(pointed["entries"][0]["term"], expected)
                self.assertEqual(hit["end"] - hit["start"], len(word))
        recovered = results[0]["entries"]
        self.assertEqual([e["term"] for e in recovered], ["güzellik", "güzellik", "güzel"])
        self.assertEqual(recovered[0]["route"], "morphology")
        self.assertTrue(recovered[0]["inflection"][0].startswith("güzel · "))
        self.assertEqual(results[-1]["entries"][0]["term"], "güzel")

    def test_accent_and_informal_fallback(self):
        words = ["güzel", "güzellik", "kitap", "kitaplık", "yapmak", "gelmek", "demek",
                 "köfte pişirmek", "pişirmek", "köfte", "iş", "ise"]
        rows = [term(word, [word]) for word in words]
        rows += [term("güzelliğinden", [["güzel", ["form"]]]), term("işe", [["iş", ["dative"]]])]
        cases = [("guzellıgınden", "güzellik"), ("kitapliginizdakilerden", "kitaplık"),
                 ("yapmaycam", "yapmak"), ("geliyom", "gelmek"), ("diycem", "demek"),
                 ("kofte pisiriyordu", "köfte pişirmek"), ("işe", "iş")]
        with TemporaryDirectory() as temp:
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows)]):
                create_library(Path(temp))
            requests = [search(word) for word, _ in cases]
            requests.append(dict(kind="pointed", text="kofte pisiriyordu", language="tr", offset=8,
                                 limit=25, morphology=True, vertical=False))
            requests.append(search("guzellıgınden", morphology=False))
            results = run([READER, "--library", temp], requests)
        for (word, expected), result in zip(cases, results[:len(cases)], strict=True):
            with self.subTest(word=word):
                self.assertEqual(result["entries"][0]["term"], expected)
        self.assertIn("future", results[2]["entries"][0]["inflection"][0])
        self.assertIn("progressive", results[3]["entries"][0]["inflection"][0])
        hit, result = results[-2]
        self.assertEqual(result["entries"][0]["term"], "köfte pişirmek")
        self.assertEqual((hit["start"], hit["end"]), (0, len("kofte pisiriyordu")))
        self.assertEqual(results[-1]["entries"][0]["term"], "güzel")

    def test_pointed_forms_restore_missing_accents_in_context(self):
        rows = [term("cim", ["letter"]), term("çim", ["grass"]),
                term("adi", ["ordinary"]), term("adım", ["step"]),
                term("cimde", [["cim", ["locative"]]]),
                term("çimde", [["çim", ["locative"]]]),
                term("adim", [["adi", ["possessive"]]]),
                term("adimin", [["adi", ["genitive"]]]),
                term("adımın", [["adım", ["genitive"]]])]
        cases = [("Ayağın cimde yürüyorsun.", "cimde", ["çim", "cim"]),
                 ('"Kaç adim?"', "adim", ["adım", "adi"]),
                 ("Asfaltta ellinci, cimde\nelli birinci adimin.", "adimin", ["adım", "adi"]),
                 ('"Kaç adım?"', "adım", ["adım", "adi"]),
                 ('"Kaç adi?"', "adi", ["adi"]),
                 ("cimde", "cimde", ["cim", "çim"])]
        with TemporaryDirectory() as temp:
            with patch("fixtures.PACKS", [("Turkish", "tr", "en", rows)]):
                create_library(Path(temp))
            requests = [dict(kind="pointed", text=sentence, language="tr", offset=sentence.index(word),
                             limit=25, morphology=True, vertical=False) for sentence, word, _ in cases]
            results = run([READER, "--library", temp], requests)
        for (_, word, expected), (hit, result) in zip(cases, results, strict=True):
            with self.subTest(word=word):
                self.assertEqual([e["term"] for e in result["entries"]], expected)
                self.assertEqual(hit["query"], word)


if __name__ == "__main__":
    unittest.main()
