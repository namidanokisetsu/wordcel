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
            ("Other direction", "en", "ja", [term("run", ["wrong target"])])]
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
        keys = {data["key"] for (data,), _ in reader.call_args_list if isinstance(data, dict) and "key" in data}
        self.assertTrue({"kitap", "kitab", "iz", "run", "unlisted"} <= keys)
        self.assertTrue({"日本", "كِتَاب"}.isdisjoint(keys))

    def test_reverse_english_gloss_in_turkish_search(self):
        with patch.object(self.library, "_native_rows", wraps=self.library._native_rows) as reader:
            sources = self.compare_search([
                ("tr", "race"), ("ordered", "race"), ("disabled", "race"),
                ("tr", 'FOOT_"race"'), ("tr", "contender"), ("tr", "run")])
        self.assertEqual(sources, [
            ["Older", "TDK", "TDK"], ["TDK", "TDK", "Older"], [], ["Older"] * 4, [], ["English Wiktionary"]])
        queries = {kwargs["plain"] for _, kwargs in reader.call_args_list if kwargs["kind"] == "exact_gloss"}
        self.assertEqual(queries, {"race", "foot race", "contender"})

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
