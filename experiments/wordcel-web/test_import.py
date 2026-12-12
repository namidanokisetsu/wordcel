from contextlib import closing
import json
from io import BytesIO
import os
import sys
from pathlib import Path
import sqlite3
import subprocess
from tempfile import TemporaryDirectory
import unittest
from zipfile import ZIP_DEFLATED, ZipFile

from PIL import Image

from fixtures import READER, create_library, import_yomitan, term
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

    def test_thumbnails(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            archive = root / "images.zip"
            sizes = [(1800, 2), (6, 4320), (1960, 9), (6000, 30), (1739, 23), (7689, 51)]
            with ZipFile(archive, "w") as z:
                z.writestr("index.json", json.dumps(dict(title="Pictures", format=3)))
                rows = []
                for i, size in enumerate(sizes):
                    image = Image.new("RGB", size, "white")
                    width, height = size
                    image.paste("#202040", (0, 0, width // 2, height // 2))
                    if i >= 4:
                        image.putalpha(202)
                        image.paste((50, 90, 110, 0), (0, 0, width // 3, height))
                    data = BytesIO()
                    image.save(data, format="PNG")
                    name = f"{i}.png"
                    z.writestr(name, data.getvalue())
                    rows.append(term(str(i), [{"type": "image", "path": name}]))
                z.writestr("term_bank_1.json", json.dumps(rows))
            reference = import_yomitan(archive, root / "reference")
            subprocess.check_output([READER, "--import", root / "rust", archive])
            expected, actual = snapshot(reference), snapshot(root / "rust" / reference.name)
            for i, row in enumerate(expected["terms"]):
                with self.subTest(size=sizes[i]):
                    name = row[-1][0]["path"].split("/")[-1]
                    size, pixels = expected[name]
                    self.assertEqual(size, actual[name][0])
                    diffs = [abs(a-b) for a,b in zip(pixels, actual[name][1], strict=True)]
                    self.assertEqual(max(diffs), 0, f"{sum(d != 0 for d in diffs)} different channels")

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
                    initial = snapshot(expected)
                    self.assertEqual(initial, snapshot(actual))
                    stamp = actual.stat().st_mtime_ns
                    subprocess.check_output(command)
                    if initial["metadata"]["image_failures"] == "0":
                        self.assertEqual(stamp, actual.stat().st_mtime_ns)
                    else:
                        self.assertEqual(initial, snapshot(actual))
                    for asset in actual.with_suffix(".assets").glob("*.png"):
                        asset.unlink()
                        subprocess.check_output(command)
                        self.assertEqual(snapshot(expected), snapshot(actual))
                    with closing(sqlite3.connect(actual)) as db:
                        db.execute("DELETE FROM metadata WHERE key='definition_tags_version'")
                        db.commit()
                    subprocess.check_output(command)
                    self.assertEqual(snapshot(expected), snapshot(actual))

                    repairs = []
                    if check_repair:
                        repairs = [("media_version", False), ("definition_tags_version", True)]
                    if initial["metadata"]["language"] == "ar":
                        repairs = [("form_metadata_version", True), ("arabic_alias_version", True)]
                    for key, rebuild in repairs:
                        for db_path in (expected, actual):
                            with closing(sqlite3.connect(db_path)) as db:
                                db.execute("DELETE FROM metadata WHERE key=?", (key,))
                                if key == "form_metadata_version":
                                    db.executescript("""
                                        DROP INDEX form_reading_key;
                                        ALTER TABLE forms DROP COLUMN reading_key;
                                        ALTER TABLE forms DROP COLUMN rules;
                                    """)
                                elif key == "arabic_alias_version":
                                    db.executescript("DROP TABLE arabic_terms; DROP TABLE arabic_forms;")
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
            with ZipFile(archive, "w") as z:
                z.writestr("index.json", json.dumps(dict(title="Media", format=3)))
                images = []
                for fmt in ("PNG", "JPEG", "GIF", "BMP", "WEBP", "AVIF"):
                    pixel = Image.new("RGB", (19, 13), (128, 128, 128))
                    if fmt in ("AVIF", "PNG", "WEBP"):
                        pixel.putalpha(127)
                    raw = BytesIO()
                    pixel.save(raw, format=fmt)
                    filename = "icons/sample." + fmt
                    z.writestr(filename, raw.getvalue())
                    images.append({"type": "image", "path": filename})
                z.writestr("icons/broken.png", b"broken")
                images.extend([{"type": "image", "path": path}
                               for path in ("icons/broken.png", "icons/missing.jpg", "../outside.bmp")])
                z.writestr("term_bank_1.json", json.dumps([term("画像", images)]))
            compare(archive, root / "reference")
            with ZipFile(archive, "w") as z:
                z.writestr("index.json", json.dumps(dict(title="Arabic Forms", format=3, sourceLanguage="ar")))
                z.writestr("term_bank_1.json", json.dumps([
                    term("كتب", ["books"], "كُتُب", "n"),
                    term("الكتب", [["كتب", ["definite"]]], "الْكُتُب", "n"),
                ]))
            compare(archive, root / "reference")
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
