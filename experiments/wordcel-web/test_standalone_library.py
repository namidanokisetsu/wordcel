from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from fixtures import PACKS, REFERENCE, create_library, term
from rust_library import READER


HERE = Path(__file__).resolve().parent
REFERENCE_DIR = HERE.parents[1] / "build/parity-reference"


def compare(directory, requests):
    sha = subprocess.check_output(["git", "-C", REFERENCE_DIR, "rev-parse", "HEAD"], text=True).strip()
    assert sha == REFERENCE
    subprocess.run(["git", "-C", REFERENCE_DIR, "diff", "--quiet", "HEAD", "--", "src"], check=True)
    lines = "".join(json.dumps(q) + "\n" for q in requests)
    def run(command, **kwargs):
        output = subprocess.run(command, input=lines, encoding="utf-8", check=True, stdout=subprocess.PIPE, **kwargs)
        return [json.loads(line) for line in output.stdout.splitlines()]
    expected = run([sys.executable, HERE / "parity/library_oracle.py", directory],
                   env=dict(os.environ, PYTHONPATH=str(REFERENCE_DIR / "src")))
    actual = run([READER, "--library", directory])
    return zip(requests, expected, actual, strict=True)


class StandaloneLibraryTests(unittest.TestCase):
    def test_inventory_and_entries(self):
        with TemporaryDirectory() as temp:
            directory = Path(temp)
            with patch("fixtures.PACKS", [*PACKS, ("Jiten", "ja", "en", [term("旧", ["old"])]),
                        ("Diacritics", "tr", "en", [term("ışık", ["light"]), term("ışığı", [["ışık", ["acc"]]]),
                                                  term("sık", ["frequent"]), term("sik", ["homograph"])])]):
                create_library(directory)
            with patch("fixtures.PACKS", [("Jiten", "ja", "en", [term("新", ["new"])])]):
                create_library(directory)
            for path in directory.glob("*.sqlite3"):
                with closing(sqlite3.connect(path)) as db:
                    meta = dict(db.execute("SELECT key,value FROM metadata"))
                    if meta["title"] == "Jiten":
                        db.execute("DELETE FROM metadata WHERE key='resource_id'")
                        db.commit()
                    if meta["title"] == "Arabic":
                        path.with_suffix(".removing").touch()
                    if meta["title"] == "TDK":
                        tdk = meta["resource_id"]
            snapshot = {p.name: p.read_bytes() for p in directory.glob("*.sqlite3")}
            queries = [("en", "ran"), ("ja", "にほん"), ("ja", "ニホン"), ("ja", "ﾆﾎﾝ"), ("ja", "新"),
                       ("ja", "旧"), ("tr", "kitap"), ("tr", "KİTAPLAR"), ("tr", "isigi"), ("tr", "sik")]
            requests = [dict(kind="inventory")]
            for prefs in ({}, {"disabled": [tdk]}, {"order": [tdk]}):
                requests += [dict(kind="preferences", preferences=prefs), dict(kind="inventory")]
                requests += [dict(kind="lookup", language=lang, text=text, limit=limit, tolerant=tolerant)
                             for lang, text in queries for limit, tolerant in [(None, True), (1, False)]]
            for request, expected, actual in compare(directory, requests):
                with self.subTest(request=request):
                    self.assertEqual(expected, actual)
            self.assertEqual(snapshot, {p.name: p.read_bytes() for p in directory.glob("*.sqlite3")})
