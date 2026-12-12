from contextlib import closing
import json
import os
import sys
from pathlib import Path
import sqlite3
import subprocess
from tempfile import TemporaryDirectory
import unittest
from zipfile import ZIP_DEFLATED, ZipFile

from PIL import Image

from fixtures import READER, create_library, term
from parity.reference import REFERENCE_DIR


def snapshot(path):
    with closing(sqlite3.connect(path)) as db:
        meta = dict(db.execute("SELECT * FROM metadata"))
        del meta["imported_at_ns"]
        for key in ("image_files", "checksum_warnings"):
            meta[key] = json.loads(meta[key])
        tables = {"metadata": meta}
        for name in ("terms", "forms", "pitches", "kanji", "frequencies", "arabic_terms", "arabic_forms"):
            if name.startswith("arabic") and meta["language"] != "ar":
                continue
            rows = db.execute(f"SELECT * FROM {name}")
            fields = [c[0] for c in rows.description]
            tables[name] = [[json.loads(v) if k in ("definitions", "labels", "data") else v
                             for k, v in zip(fields, row)] for row in rows]
        db.execute("CREATE VIRTUAL TABLE temp.words USING fts5vocab(main, gloss_search, instance)")
        tables["search"] = list(db.execute("SELECT * FROM words ORDER BY term, doc, offset"))
        for file in meta["image_files"]:
            with Image.open(path.with_suffix(".assets") / file) as image:
                tables[file] = image.size, image.convert("RGBA").tobytes()
        return tables


class ImportTests(unittest.TestCase):
    maxDiff = 2200

    def test_import(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            dest = root / "rust"

            def compare(path, directory, *, check_repair=False):
                oracle = [
                    sys.executable, "-c",
                    "from pathlib import Path; import sys; from wordcel.dictionary.library import import_yomitan; "
                    "print(import_yomitan(*map(Path,sys.argv[1:])).name)",
                    path, directory]
                env = dict(os.environ, PYTHONPATH=str(REFERENCE_DIR / "src"))
                name = subprocess.check_output(oracle, env=env, text=True)
                expected = directory / name.strip()
                actual = dest / expected.name
                command = [READER, "--import", dest, path]
                subprocess.check_output(command)
                with self.subTest(pack=expected.name):
                    self.assertEqual(snapshot(expected), snapshot(actual))
                    stamp = actual.stat().st_mtime_ns
                    subprocess.check_output(command)
                    self.assertEqual(stamp, actual.stat().st_mtime_ns)
                    for asset in actual.with_suffix(".assets").glob("*.png"):
                        asset.unlink()
                        subprocess.check_output(command)
                        self.assertEqual(snapshot(expected), snapshot(actual))
                    with closing(sqlite3.connect(actual)) as db:
                        db.execute("DELETE FROM metadata WHERE key='definition_tags_version'")
                        db.commit()
                    subprocess.check_output(command)
                    self.assertEqual(snapshot(expected), snapshot(actual))

                    if check_repair:
                        for key, rebuild in (("media_version", False), ("definition_tags_version", True)):
                            for db_path in (expected, actual):
                                with closing(sqlite3.connect(db_path)) as db:
                                    db.execute("DELETE FROM metadata WHERE key=?", (key,))
                                    db.commit()
                            with closing(sqlite3.connect(expected.as_uri() + "?mode=ro", uri=True)) as qt, \
                                    closing(sqlite3.connect(actual.as_uri() + "?mode=ro", uri=True)) as rust:
                                def available(db):
                                    return db.execute("SELECT value FROM metadata WHERE key=?", (key,)).fetchone()
                                self.assertIsNone(available(qt))
                                self.assertIsNone(available(rust))
                                subprocess.check_output(oracle, env=env)
                                subprocess.check_output(command)
                                self.assertEqual(available(qt), available(rust))
                            reference = snapshot(expected)
                            self.assertEqual(key in reference["metadata"], rebuild)
                            self.assertEqual(reference, snapshot(actual))

            create_library(root / "reference", compare)
            archive = root / "test.zip"
            with ZipFile(archive, "w") as z:
                z.writestr("index.json", json.dumps(dict(title="Japanese", format=3)))
                z.writestr("tag_bank_1.json", json.dumps([["n", "partOfSpeech", 0, "noun", 0]]))
                row = term("猫", ["cat"], "ねこ")
                row[2] = "n"
                z.writestr("term_bank_1.json", json.dumps([row]))
                z.writestr("term_meta_bank_1.json", json.dumps([["猫", "freq", 12]]))
                z.writestr("kanji_bank_1.json", json.dumps([["猫", "ビョウ", "ねこ", "", ["cat"], {}]]))
            compare(archive, root / "reference", check_repair=True)
            for version in (1, 2):
                with ZipFile(archive, "w", compression=ZIP_DEFLATED) as z:
                    z.writestr("index.json", json.dumps(dict(title="Legacy", version=version)))
                    z.writestr("kanji_bank_1.json", json.dumps([["水", "スイ", "みず", "", "water"]]))
                    z.writestr("term_bank_10.json", json.dumps([term("川", ["river"])]))
                    z.writestr("term_bank_2.json", json.dumps([term("水", ["water"])]))
                data = bytearray(archive.read_bytes())
                # Change the central directory CRC, leaving the deflated stream intact.
                data[data.rindex(b"PK\x01\x02") + 16] ^= 1
                archive.write_bytes(data)
                compare(archive, root / "reference")
            before = {p.name: p.read_bytes() for p in dest.glob("*.sqlite3")}
            with ZipFile(archive, "a") as z:
                z.writestr("term_bank_11.json", "[")
            result = subprocess.run([READER, "--import", dest, archive], capture_output=True)
            self.assertNotEqual(0, result.returncode)
            self.assertEqual(before, {p.name: p.read_bytes() for p in dest.glob("*.sqlite3")})
