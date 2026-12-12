from contextlib import closing
from dataclasses import asdict
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from PyQt6.QtCore import QSettings
from PyQt6.QtWidgets import QApplication

from fixtures import PACKS, REFERENCE, create_library, node, term
from rust_library import RustLibrary
from trial_engine import PopupLookup
from wordcel.dictionary.library import Library
from wordcel.dictionary.search import SearchEngine


HERE = Path(__file__).resolve().parent


class RustLookupTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.app = QApplication.instance() or QApplication([])

    def setUp(self):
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
        with patch("fixtures.PACKS", packs):
            create_library(self.directory)
        for path in self.directory.glob("*.sqlite3"):
            with closing(sqlite3.connect(path)) as db:
                if dict(db.execute("SELECT key,value FROM metadata"))["title"] == "Older":
                    db.executescript("""
                        DROP INDEX form_reading_key;
                        ALTER TABLE forms DROP COLUMN reading_key;
                        ALTER TABLE forms DROP COLUMN rules;
                        DELETE FROM metadata WHERE key IN ('form_metadata_version','definition_tags_version');
                    """)
        self.before = self.pack_bytes()
        self.engine = SearchEngine(self.directory, library_factory=RustLibrary)
        self.addCleanup(self.engine.close)
        self.library = self.engine.library
        self.assertIsNotNone(self.library.reader)
        settings = QSettings(str(root / "test.ini"), QSettings.Format.IniFormat)
        ids = {meta["title"]: meta["resource_id"] for _, meta, _ in self.library.packs}
        for profile in ("ordered", "disabled"):
            settings.setValue(f"profiles/{profile}/language", "tr")
            settings.setValue(f"profiles/{profile}/dictionaries/order", [ids["Turkish Wiktionary"], ids["TDK"]])
        settings.setValue("profiles/disabled/dictionaries/disabled", [ids["Older"], ids["TDK"]])
        self.worker = PopupLookup(self.engine, settings)

    def pack_bytes(self):
        return {p.name: p.read_bytes() for p in self.directory.iterdir() if p.is_file()}

    def compare_search(self, cases):
        inputs, actual, payloads = [], [], []
        search = self.engine.search

        def capture(text, **options):
            result = search(text, **options)
            inputs.append((self.library.preferences, text, options))
            actual.append(asdict(result))
            return result

        with patch.object(self.engine, "search", side_effect=capture), \
                patch.object(self.library, "_fallback", side_effect=AssertionError("Reader failed")), \
                patch("trial_engine.model_available", return_value=False):
            for profile, text in cases:
                payloads.append(self.worker.lookup(dict(language=profile, text=text, preview=False, id=1)))

        reference = HERE.parents[1] / "build/parity-reference"
        sha = subprocess.check_output(["git", "-C", reference, "rev-parse", "HEAD"], text=True).strip()
        self.assertEqual(sha, REFERENCE)
        subprocess.run(["git", "-C", reference, "diff", "--quiet", "HEAD", "--", "src"], check=True)
        oracle = subprocess.run([sys.executable, HERE / "parity/search_oracle.py", self.directory],
                                env=dict(os.environ, PYTHONPATH=str(reference / "src")),
                                input=json.dumps(inputs), capture_output=True, encoding="utf-8")
        self.assertEqual(oracle.returncode, 0, oracle.stderr)
        self.assertEqual(json.loads(json.dumps(actual)), json.loads(oracle.stdout))
        self.assertEqual(self.pack_bytes(), self.before)
        return [[entry["source"] for entry in payload["entries"]] for payload in payloads]

    def test_exact_search(self):
        with patch.object(self.library, "_request", wraps=self.library._request) as reader:
            sources = self.compare_search([
                ("tr", "kitap"), ("ordered", "kitap"), ("disabled", "kitap"),
                ("tr", "kitab"), ("tr", "İZ"), ("tr", "izler"),
                ("tr", "run"), ("tr", "unlisted"), ("ja", "日本"), ("ar", "كِتَاب")])
        self.assertEqual(sources, [
            ["Older", "TDK", "Turkish Wiktionary"], ["Turkish Wiktionary", "TDK", "Older"],
            ["Turkish Wiktionary"], ["Older"], ["Older"] * 3, ["Older"] * 3,
            ["English Wiktionary"], [], ["Japanese"], ["Arabic"]])
        keys = {key for (data,), _ in reader.call_args_list if isinstance(data, dict) and data["kind"] == "forms"
                for key in data["keys"]}
        self.assertTrue({"kitap", "kitab", "iz", "run", "unlisted"} <= keys)
        self.assertIn("日本", keys)
        self.assertNotIn("كِتَاب", keys)

    def test_japanese_kana_and_form_chains(self):
        words = [term("橋", ["bridge"], "はし"), term("ハシ", ["chopsticks"]),
                 term("オハシ", [["橋", ["polite"]]]), term("御箸", [["おはし", ["alternative"]]])]
        with patch("fixtures.PACKS", [("Kana", "ja", "en", words)]):
            create_library(self.directory)
        self.engine.refresh()
        self.before = self.pack_bytes()
        with patch.object(Library, "_form_matches", side_effect=AssertionError("Python traversed forms")):
            sources = self.compare_search([("ja", query) for query in ("はし", "ハシ", "おはし", "御箸")])
        self.assertEqual(sources[:3], [["Kana", "Kana"], ["Kana", "Kana"], ["Kana"]])

    def test_reverse_english_gloss_in_turkish_search(self):
        with patch.object(self.library, "_native_query", wraps=self.library._native_query) as reader:
            sources = self.compare_search([
                ("tr", "race"), ("ordered", "race"), ("disabled", "race"),
                ("tr", 'FOOT_"race"'), ("tr", "contender"), ("tr", "run")])
        self.assertEqual(sources, [
            ["Older", "TDK", "TDK"], ["TDK", "TDK", "Older"], [], ["Older"] * 4, [], ["English Wiktionary"]])
        queries = {kwargs["plain"] for _, kwargs in reader.call_args_list if kwargs["kind"] == "exact_gloss"}
        self.assertEqual(queries, {"race", "foot race", "contender"})

    def test_imported_forms_through_search(self):
        cases = [
            ("tr", "ran"), ("tr", "saw"), ("tr", "sawn"), ("tr", "unsawn"),
            ("tr", "unwitnessed"), ("tr", "missingform"), ("tr", "kitaplar"),
            ("ordered", "kitaplar"), ("disabled", "kitaplar"), ("tr", "izler"),
            ("tr", "bugün"), ("tr", "yonler"), ("tr", "çıkış")]
        with patch.object(Library, "_form_matches", side_effect=AssertionError("Python traversed exact forms")):
            sources = self.compare_search(cases)
        self.assertEqual(sources, [
            ["English Wiktionary"], ["Verb forms"] * 2, ["Verb forms"] * 2,
            ["Verb forms"] * 2, ["Verb forms"], [],
            ["Older", "TDK", "Turkish Wiktionary"], ["Turkish Wiktionary", "TDK", "Older"],
            ["Turkish Wiktionary"], ["Older"] * 3, ["Noun forms"], ["Noun forms"], ["Noun forms"]])

    def test_form_traversal_limits_match_reference(self):
        forms = [term("fanout", [[f"node{i:02}", []] for i in range(65)]),
                 term("node00", [[f"leaf{i:02}", []] for i in range(64)]),
                 term("analyses", [["analysis", [f"reading {i}"]] for i in range(10)])]
        words = [term(key, [key]) for key in ("node63", "node64", "leaf62", "leaf63", "analysis")]
        with patch("fixtures.PACKS", [("Bounds", "en", "tr", forms + words)]):
            create_library(self.directory)
        self.engine.refresh()
        self.before = self.pack_bytes()
        with patch.object(Library, "_form_matches", side_effect=AssertionError("Python traversed exact forms")):
            self.assertEqual(self.compare_search([("tr", "fanout"), ("tr", "analyses")]),
                             [["Bounds", "Bounds"], ["Bounds"]])

    def test_turkish_accent_recovery_through_search(self):
        cases = [("tr", word) for word in (
            "isik", "IŞIK", "İŞİĞİ", "isigi", "yonler", "bugun", "sik", "sık", "çıkış", "qzz")]
        with patch.object(Library, "_form_matches", side_effect=AssertionError("Python traversed forms")), \
                patch.object(Library, "_lookup_keys", side_effect=AssertionError("Python read term rows")), \
                patch.object(self.library, "_native_query", wraps=self.library._native_query) as reader:
            sources = self.compare_search(cases)
        self.assertEqual(sources, [["Noun forms"]] * 6 + [["Noun forms"] * 2] * 2 + [["Noun forms"], []])
        keys = [key for _, query in reader.call_args_list if query["kind"] == "folded" for key in query["keys"]]
        self.assertTrue({"isik", "isigi", "yon", "bu gun", "sik", "cag"} <= set(keys))

    def test_reader_exit_replays_query_in_python_until_inventory_refresh(self):
        self.library.reader.kill()
        self.library.reader.wait()
        with self.assertLogs("rust_library", level="WARNING"):
            result = self.engine.search("race", source="en", foreign="tr")
        self.assertEqual([e.term for e in result.entries], ["eş", "koşmak", "yarışmak"])
        self.assertIsNone(self.library.reader)
        self.engine.refresh()
        self.assertIsNotNone(self.library.reader)
        with patch.object(self.library, "_fallback", side_effect=AssertionError("Reader failed")):
            self.assertEqual(self.engine.search("race", source="en", foreign="tr"), result)

    def test_reader_exit_between_exact_and_folded_queries_preserves_labels(self):
        request = self.library._request

        def disconnect(data):
            if data["kind"] == "folded":
                self.library.reader.kill()
                self.library.reader.wait()
            return request(data)

        with patch.object(self.library, "_request", side_effect=disconnect), self.assertLogs("rust_library"):
            result = self.engine.search("çıkış", source="tr", foreign="tr")
        self.assertEqual([(e.term, e.route, e.inflection) for e in result.entries],
                         [("çağ", "form spelling", ("direct folded",))])
