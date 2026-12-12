from contextlib import closing
from pathlib import Path
import sqlite3
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from fixtures import PACKS, create_library, node, term
from test_standalone_library import compare


class RustLookupTests(unittest.TestCase):
    def test_dictionary_order_forms_and_reverse_search(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        self.directory = root / "dictionary #1"
        high = term("İz", ["trace"], "iz", "n")
        high[4] = 2
        packs = [*PACKS, ("Older", "tr", "en", [
            term("iz", ["track"]), high, term("iz", ["trail"]),
            term("kitap", ["volume"], "kitab"), term("izler", [["iz", ["plural"]]]),
            term("eş", ["to race"]), term("madalya", ["win a race", "a strong contender"]),
            term("sürat", [{"type": "structured-content", "content": node("span", "foot race; sprint")}]),
            term("yarış", ["foot race (sport)"]), term("koşu", ["to foot race (rare)"]),
            term("müsabaka", ["foot race, sprint"])]),
            ("Verb forms", "en", "tr", [
                term("saw", ["a cutting tool", ["see", ["past"]], ["see", ["preterite"]]]),
                term("see", ["perceive", ["saw", ["cycle"]]]),
                term("sawn", [["saw", []]]), term("unsawn", [["sawn", ["negative"]]]),
                term("unwitnessed", [["unsawn", ["outer"]]]),
                term("missingform", [["missingbase", []]])]),
            ("Other direction", "en", "ja", [term("run", ["wrong target"]), term("ran", [["saw", []]])]),
            ("Noun forms", "tr", "en", [
                term("kitaplar", [["kitap", ["nominative plural"]]]),
                term("bugün", [["bu gün", ["joined spelling"]], ["geçen gün", ["unrelated"]]]),
                term("bu gün", ["today"]), term("geçen gün", ["the other day"]),
                term("yönler", [["yön", ["plural"]]]), term("yön", ["direction"]),
                term("ışık", ["light"]), term("ışığı", [["ışık", ["accusative"]]]),
                term("sık", ["frequent"]), term("sik", ["literal homograph"]),
                term("çıkış", [["ara", ["first"]]]), term("ara", [["cag", ["second"]]]),
                term("cikis", [["cag", ["direct folded"]]]), term("çağ", ["era"])])]
        words = [term("橋", ["bridge"], "はし"), term("ハシ", ["chopsticks"]),
                 term("オハシ", [["橋", ["polite"]]]), term("御箸", [["おはし", ["alternative"]]])]
        packs.append(("Kana", "ja", "en", words))
        forms = [term("fanout", [[f"node{i:02}", []] for i in range(65)]),
                 term("node00", [[f"leaf{i:02}", []] for i in range(64)]),
                 term("analyses", [["analysis", [f"reading {i}"]] for i in range(10)])]
        words = [term(key, [key]) for key in ("node63", "node64", "leaf62", "leaf63", "analysis")]
        packs.append(("Bounds", "en", "tr", forms + words))
        ids = {}
        with patch("fixtures.PACKS", packs):
            create_library(self.directory)
        for path in self.directory.glob("*.sqlite3"):
            with closing(sqlite3.connect(path)) as db:
                meta = dict(db.execute("SELECT key,value FROM metadata"))
                ids[meta["title"]] = meta["resource_id"]
                if meta["title"] == "Older":
                    db.executescript("""
                        DROP INDEX form_reading_key;
                        ALTER TABLE forms DROP COLUMN reading_key;
                        ALTER TABLE forms DROP COLUMN rules;
                        DELETE FROM metadata WHERE key IN ('form_metadata_version','definition_tags_version');
                    """)
        before = self.pack_bytes()
        order = [ids["Turkish Wiktionary"], ids["TDK"]]
        disabled = [ids["Older"], ids["TDK"]]
        queries = {
            "tr": ["kitap", "kitab", "İZ", "izler", "run", "unlisted", "race", 'FOOT_"race"', "contender",
                   "ran", "saw", "sawn", "unsawn", "unwitnessed", "missingform", "kitaplar", "bugün", "yonler",
                   "çıkış", "fanout", "analyses", "isik", "IŞIK", "İŞİĞİ", "isigi", "bugun", "sik", "sık", "qzz"],
            "ja": ["日本", "はし", "ハシ", "おはし", "御箸"],
            "ar": ["كِتَاب"],
        }
        requests = []
        for prefs in ({}, dict(order=order), dict(order=order, disabled=disabled)):
            requests.append(dict(kind="preferences", preferences=prefs))
            requests.extend(dict(kind="search", foreign=language, partner="en", text=text, exact_only=exact,
                                 romaji=True, max_length=25) for language, words in queries.items()
                            for text in words for exact in (True, False))
        for request, expected, actual in compare(self.directory, requests):
            with self.subTest(request=request):
                self.assertEqual(expected, actual)
        self.assertEqual(self.pack_bytes(), before)

    def pack_bytes(self):
        return {p.name: p.read_bytes() for p in self.directory.iterdir() if p.is_file()}
