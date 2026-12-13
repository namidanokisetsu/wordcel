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
from zipfile import ZipFile

from fixtures import READER, PACKS, create_library, term
from parity.reference import HERE, REFERENCE_DIR
from wordcel.dictionary.library import import_yomitan


def compare(directory, requests):
    lines = "".join(json.dumps(q) + "\n" for q in requests)
    def run(command, **kwargs):
        output = subprocess.run(command, input=lines, encoding="utf-8", check=True, stdout=subprocess.PIPE, **kwargs)
        return [json.loads(line) for line in output.stdout.splitlines()]
    expected = run([sys.executable, HERE / "parity/library_oracle.py", directory],
                   env=dict(os.environ, PYTHONPATH=str(REFERENCE_DIR / "src")))
    actual = run([READER, "--library", directory])
    return zip(requests, expected, actual, strict=True)


class StandaloneLibraryTests(unittest.TestCase):
    def test_partial_english_search_suggests_dictionary_words_without_matching_them(self):
        with TemporaryDirectory() as temp:
            path = Path(temp)
            rows = [term(word, ["definition"]) for word in ("build", "building", "build", "Buli")]
            with patch("fixtures.PACKS", [("English", "en", "ja", rows)]):
                create_library(path)
            request = dict(kind="search", foreign="en", partner="ja", text="buil",
                           exact_only=False, romaji=False, max_length=25)
            result = json.loads(subprocess.check_output([READER, "--library", path],
                                input=json.dumps(request) + "\n", encoding="utf-8"))
            self.assertEqual(result["entries"], [])
            self.assertEqual(result["suggestions"][:2], ["build", "building"])

    def test_anki_fields(self):
        from fixtures import node
        rich = {"type":"structured-content","content":[
            node("span","noun","part-of-speech-info"),node("span","countable","tag"),
            {"tag":"ol","content":[{"tag":"li","content":["cat ", {"tag":"ruby","content":[
                "猫",node("rp","("),node("rt","ねこ"),node("rp",")")]}]}]},
            {"tag":"details","content":[node("summary","Example"),node("b","A & B")]},
            {"tag":"div","dir":"rtl","style":{"paddingLeft":"6em","color":"red"},"content":"كتاب"},
            {"tag":"table","content":[{"tag":"tr","content":[{"tag":"td","colSpan":2,"content":"x"}]}]},
            {"tag":"a","content":[{"data":{"alt":"see"},"content":"unused"}]},
            {"tag":"span","style":{"borderWidth":"1px"},"content":"rare"},
            {"tag":"img","path":"unavailable","alt":"<cat>"}]}
        packs = [("A & B", "ja", "en", [term("猫", ["cat <pet>", "kitten & cat",rich], "ねこ"), term("日本", ["Japan"], "にほん")]),
                 ("Other", "ja", "en", [term("猫", ["feline"], "ねこ"), term("猫舌", ["sensitive"], "ねこじた"), term("本", ["book"], "ほん")]),
                 ("Arabic", "ar", "en", [term("كتب", ["write"], "كَتَبَ", "v")])]
        with TemporaryDirectory() as temp:
            directory = Path(temp)
            with patch("fixtures.PACKS", packs):
                create_library(directory, extra_meta=[
                    ["猫", "pitch", {"reading":"ねこ", "pitches":[{"position":1}, {"position":0},
                        {"position":"HL", "nasal":[1], "devoice":[2], "tags":["<rare>", "A & B"]}]}]])
            requests = [dict(kind="anki", text=text, language=language, sentence="猫と猫舌の本 & b\n<test>未知",
                             encountered=form, selection="it's\nhere", translation='"<x>"')
                        for text, language, form in [("猫", "ja", "猫たち"), ("日本","ja","日本"), ("كتب", "ar", "")]]
            for request, expected, actual in compare(directory, requests):
                self.assertEqual(expected, actual, request)
                if request["text"] == "日本":
                    self.assertIn("Strokes 4", actual["kanji-details"])
                if request["text"] == "猫":
                    for fragment in ("<ruby>猫<rt>ねこ</rt></ruby>", "[noun · countable]", 'colspan="2"', 'dir="rtl"'):
                        self.assertIn(fragment, actual["glossary"])
                    for mark in ("○", "dotted", "ꜜ", "&lt;rare&gt;"):
                        self.assertIn(mark, actual["pitch"])

    def test_translation_stream(self):
        def event(content, finish=None):
            data = dict(choices=[dict(delta=dict(content=content), finish_reason=finish)])
            return "data: " + json.dumps(data, ensure_ascii=False) + "\r\n\r\n"
        done = "data: [DONE]\n\n"
        usage = 'data: {"choices":[],"usage":{}}\n\n'
        streams = [event(None) + event("<thi") + event("nk>hidden") + event("</think> 猫") +
                   event(" ev", "stop") + usage + done, event("half", "length") + done,
                   event("half"), usage + done, event("<think>") + done, "data: broken\n\n",
                   event(1) + done, event("Türkçe") + done]
        with TemporaryDirectory() as temp:
            requests = [dict(kind="translation", text="試す。 猫です！\n\nParagraf. Yeni söz 😀", limit=i+2, stream=s)
                        for i, s in enumerate(streams)]
            for request, expected, actual in compare(Path(temp), requests):
                self.assertEqual(expected, actual, request)

    def test_translation_endpoint(self):
        values = ["http://localhost:8766/v1/", "http://127.0.0.2", "http://[::1]:8000/v1",
                  "http://localhost:99999", "http://localhost:0", "http://127.0.0.1:80/../x",
                  "http://localhost/%2e", "http://localhost@remote", "http://user@localhost",
                  "http://127.0.0.1?query", "https://localhost", "http://example.org"]
        with TemporaryDirectory() as temp:
            for request, expected, actual in compare(Path(temp), [dict(kind="endpoint", text=x) for x in values]):
                self.assertEqual(expected, actual, request)

    def test_anki_catalog(self):
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
        from threading import Thread
        received = []
        values = dict(version=6, deckNames=["Default", "日本語::単語"], modelNames=["Basic", "Vocabulary"],
                      modelFieldNames=["Expression", "Reading", "Meaning", "Ｄｅｆｉｎｉｔｉｏｎ", "Pronunciaton",
                                       "Word Audio", "Pitch Positions", "Unknown", "SENTENCE-TRANSLATION",
                                       "Pitch Categoris", "Frequncy", "Word readin", "Chosen definition", "Sentance"])
        values.update(modelNamesAndIds={"Basic":42,"Vocabulary":19},
                      deckNamesAndIds={"A":1,"A::B":2,"A::C":3,"AB":4,"Another":5}, findNotes=[])

        def respond(body):
            if body["action"] == "multi":
                return [dict(result=respond(action), error=None) for action in body["params"]["actions"]]
            received.append(body)
            return values[body["action"]]

        class Server(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_POST(self):
                assert self.path == "/"
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                result = respond(body)
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(json.dumps(dict(result=result, error=None)).encode())

        with TemporaryDirectory() as temp, ThreadingHTTPServer(("127.0.0.1", 0), Server) as server:
            Thread(target=server.serve_forever, daemon=True).start()
            try:
                endpoint = f"http://localhost:{server.server_port}/"
                requests = [dict(kind="anki_catalog", endpoint=endpoint, model=model, key=key)
                            for key in ("fixture", None) for model in (None, "Vocabulary")]
                for request, expected, actual in compare(Path(temp), requests):
                    self.assertEqual(expected, actual, request)
                self.assertEqual(len(received), 16)
                self.assertEqual(received[:8], received[8:])
                received.clear()
                requests = [dict(kind="anki_check", endpoint=endpoint, key="fixture",
                                 expression=r"猫 &amp; dog\&quot;&#x27;", deck="A::B", model="Basic",
                                 fields={"Expression":"expression"}, allow=allow,
                                 duplicates=dict(scope=scope, decks=["Another"], all_models=all_models))
                            for scope in ("deck", "deckroot", "decks", "collection")
                            for allow in (True, False) for all_models in (True, False)]
                for request, expected, actual in compare(Path(temp), requests):
                    self.assertEqual(expected, actual, request)
                self.assertEqual(len(received), 76)
                self.assertEqual(received[:38], received[38:])
            finally:
                server.shutdown()

    def test_translation_requests(self):
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
        from threading import Thread
        received = []
        class Server(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_POST(self):
                payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                received.append((self.path, self.headers["Accept"], payload))
                stream = payload["stream"] and "猫" in payload["messages"][0]["content"]
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream" if stream else "application/json")
                self.end_headers()
                self.wfile.write(b'data: {"choices":[{"delta":{"content":"cat"}}]}\n\ndata: [DONE]\n\n'
                                 if stream else b'{"choices":[{"message":{"content":"<think>...</think> cat"}}]}')

        with TemporaryDirectory() as temp, ThreadingHTTPServer(("127.0.0.1", 0), Server) as server:
            Thread(target=server.serve_forever, daemon=True).start()
            try:
                endpoint = f"http://127.0.0.1:{server.server_port}/v1"
                requests = [dict(kind="translate", text=text, endpoint=endpoint, stream=stream)
                            for text, stream in [("猫", True), ("ねこ", True), ("猫", False)]]
                for request, expected, actual in compare(Path(temp), requests):
                    self.assertEqual(expected, actual, request)
                    self.assertEqual(actual, "cat")
                self.assertEqual(len(received), 6)
                self.assertEqual(received[:3], received[3:])
            finally:
                server.shutdown()

    def test_local_recordings(self):
        with TemporaryDirectory() as temp:
            path = Path(temp) / "android.db"
            with closing(sqlite3.connect(path)) as db:
                db.executescript("""
                    CREATE TABLE entries(id INTEGER PRIMARY KEY, expression, reading, source, file);
                    CREATE TABLE android(id INTEGER PRIMARY KEY, file, source, data);
                    INSERT INTO entries VALUES (1,'食べる','たべる','B','lost.mp3'),
                     (2,'食べる','たべる','B','b.mp3'),(3,'食べる','たべる','A','a.mp3'),
                     (4,'かな',NULL,'C','c.wav'),(5,'かな','','B','b.mp3'),(6,'かな','かな','A','a.mp3');
                    INSERT INTO android VALUES (1,'a.mp3','A',X'00FF'),(2,'b.mp3','B',X'0102'),
                     (3,'c.wav','C',X'ABCD'),(4,'b.mp3','B',X'FF');
                """)
            previous = path.read_bytes()
            requests = [dict(kind="audio", text=word, reading=reading, sources=sources, strict=strict)
                        for word, reading in [("食べる","たべる"), ("食べる",""), ("かな",""), ("かな","かな")]
                        for sources in [["A"], ["B","A"], ["C"], ["missing"], []] for strict in (True,False)]
            for request, expected, actual in compare(Path(temp), requests):
                self.assertEqual(expected, actual, request)
            self.assertEqual(path.read_bytes(), previous)

    def test_romaji_table_and_long_vowels(self):
        from romkan2 import ROMKAN_H
        words = ["Tōkyō", "ŌSAKA", "gakkō", "shin'you", "konnichiha", "んna", "新 kan sen", "run!", "１２"]
        with TemporaryDirectory() as temp:
            for request, expected, actual in compare(Path(temp), [dict(kind="romaji", text=t) for t in [*ROMKAN_H, *words]]):
                with self.subTest(request=request):
                    self.assertEqual(expected, actual)

    def test_spelling_recovery(self):
        packs = [
            ("Russian", "ru", "en", [term("всё", ["everything"]), term("все", ["everyone"]),
                term("берёза", ["birch"]), term("пойти", ["go"]), term("пошёл", [["пойти", ["past"]]])]),
            ("Persian", "fa", "en", [term("کتاب", ["book"]), term("میکنم", ["do"])]),
            ("Arabic", "ar", "en", [term("كتب", ["write"], "كَتَبَ", "v"),
                term("يكتب", [["كتب", ["imperfective"]]], "", "v"), term("يد", ["hand"], "", "n")])]
        with TemporaryDirectory() as temp:
            directory = Path(temp)
            with patch("fixtures.PACKS", packs):
                create_library(directory)
            requests = [dict(kind="search", foreign=lang, partner="en", text=t, source=lang, exact_only=exact,
                             romaji=False, max_length=25, morphology=False)
                        for lang, words in [("ru", ["все", "всё", "береза", "пошел", "еееееее"]),
                                            ("ar", ["سَيَكتب", "وسيكتب", "فسيكتب", "سيد"]),
                                            ("fa", ["كتاب", "مي\u200cكنم", "می\u200cکنم"])]
                        for t in words for exact in (False, True)]
            requests += [dict(kind="pointed", language=lang, text=text, offset=1, limit=25,
                              vertical=False, morphology=False)
                         for lang, text in [("fa", "مي‌كنم"), ("ru", "пошел"), ("ar", "وسيكتب")]]
            for request, expected, actual in compare(directory, requests):
                with self.subTest(request=request):
                    if request["kind"] == "pointed":
                        self.assertTrue(expected[1]["entries"])
                    self.assertEqual(expected, actual)

    def test_arabic_form_paths(self):
        lexicon = [term("كتب", ["books"], "كُتُب", "n"), term("كتب", ["wrote"], "كَتَبَ", "v"),
                   term("كِتَاب", ["book"], "", "n"), term("أمل", ["hope"]), term("امل", ["other"])]
        forms = [term("الكتب", [["كتب", ["definite"]]], "الْكُتُب", "n"),
                 term("وبالكتب", [["الكتب", ["with"]], ["الكتب", ["another"]]]),
                 term("كتب", [["كِتَاب", ["plural"]]], "", "n"),
                 term("يكتب", [["كتب", ["imperfective"]]], "", "v"),
                 term("دور", [["يدور", []]]), term("يدور", [["دور", []]])]
        cases = ["كتب", "كُتب", "كَتب", "كـتب", "کُتُب", "الكتب", "الْكُتُب", "الْكَتَب", "وبالكتب",
                 "كتاب", "كِتاب", "يكتب", "يدور", "أمل", "امل", "أمل"]
        requests = [dict(kind="lookup", language="ar", text=t, limit=n, tolerant=True)
                    for t in cases for n in (1, 60, None)]
        with TemporaryDirectory() as temp:
            directory = Path(temp)
            with patch("fixtures.PACKS", [("Arabic", "ar", "en", lexicon), ("Forms", "ar", "en", forms)]):
                create_library(directory, lambda path, dest: subprocess.check_output([READER, "--import", dest, path]))
            for legacy in (False, True):
                if legacy:
                    for path in directory.glob("*.sqlite3"):
                        with closing(sqlite3.connect(path)) as db:
                            db.execute("DELETE FROM metadata WHERE key IN ('form_metadata_version','arabic_alias_version')")
                            db.commit()
                for request, expected, actual in compare(directory, requests):
                    with self.subTest(request=request, legacy=legacy):
                        self.assertEqual(expected, actual)

    def test_japanese_ranking_and_prefixes(self):
        words = [term(t, ["fixture"], reading, rules) for t, reading, rules in [
            ("読む", "よむ", "v5"), ("行く", "いく", "v5"), ("書く", "かく", "v5"),
            ("食べる", "たべる", "v1"), ("食べられる", "たべられる", "v1"), ("する", "する", "vs"),
            ("下", "した", ""), ("書", "しょ", ""), ("橋", "はし", ""), ("箸", "はし", ""),
            ("語彙力", "ごいりょく", ""), ("語彙", "ごい", ""), ("あ" * 26, "", "")]]
        words += [term(f"語{i}", ["sense"], "あれ") for i in range(65)]
        words += [term("あれ", [f"sense {i}"], "あれ") for i in range(61)]
        with TemporaryDirectory() as temp:
            root = Path(temp)
            directory = root / "packs"
            with patch("fixtures.PACKS", [(source, "ja", "en", words) for source in ("A", "B")]):
                create_library(directory)
            archive = root / "metadata.zip"
            for mode in ("rank-based", "occurrence-based"):
                with ZipFile(archive, "w") as z:
                    z.writestr("index.json", json.dumps(dict(title=mode, format=3, frequencyMode=mode)))
                    values = {"橋": 20, "箸": 2000, "下": 1000, "する": 10} if mode == "rank-based" else {"箸": 1}
                    z.writestr("term_meta_bank_1.json", json.dumps([[t, "freq", n] for t, n in values.items()]))
                import_yomitan(archive, directory)
            cases = ["読んでいるところです。", "行かなかった", "書けなかった", "食べられた", "した", "はし",
                     "語彙力", "あれ", "あ" * 26, "𠀋失敗"]
            requests = [dict(kind="japanese", text=t, max_length=n, full_only=full, prefer_spelling=prefer)
                        for t in cases for n, full, prefer in [(25, False, True), (2, False, True), (25, True, False)]]
            for request, expected, actual in compare(directory, requests):
                with self.subTest(request=request):
                    self.assertEqual(expected, actual)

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
            for profile, query in [("tr","kitap"), ("tr"," kitApLar "), ("tr","race"), ("tr","run"), ("tr","isigi"),
                                   ("tr","kitax"), ("tr","not a sentence?"), ("ja","日本"), ("ja","nihon"), ("ja","Japan"),
                                   ("ja","日本へ"), ("ja","𠀋"), ("en","ran"), ("en","日本"), ("en","run"), ("tr","")]:
                requests += [dict(kind="search", foreign=profile, partner="ja" if profile == "en" else "en",
                                  text=query, exact_only=exact, romaji=True, max_length=25) for exact in (True,False)]
            for lang in ("tr", "en", "ja", "zh-Hans", "th", "ar"):
                requests += [dict(kind="spans", language=lang, text=text) for text in
                             ("前𠀋へ。 ガ", "Ankara’ya ².² 12,5", "كِتَاب ته\u200cران", "กี่บาท")]
            for lang, query in [("tr","book"), ("tr","race"), ("tr",'FOOT_"race"'), ("ja","Japan"), ("en","move quickly")]:
                requests += [dict(kind="reverse", text=query, language=lang, limit=30, exact_gloss=exact) for exact in (True, False)]
            for lang, query in [("tr","ktiap"), ("tr","kitaps"), ("tr","ktap"), ("tr","kitax"), ("tr","kütüp"),
                                ("en","rnu"), ("ja","日本で"), ("tr","1a"), ("tr","a"*41)]:
                requests.append(dict(kind="suggest", text=query, language=lang, limit=8))
            for prefs in ({}, {"disabled": [tdk]}, {"order": [tdk]}):
                requests += [dict(kind="preferences", preferences=prefs), dict(kind="inventory")]
                requests += [dict(kind="lookup", language=lang, text=text, limit=limit, tolerant=tolerant)
                             for lang, text in queries for limit, tolerant in [(None, True), (1, False)]]
            for request, expected, actual in compare(directory, requests):
                with self.subTest(request=request):
                    self.assertEqual(expected, actual)
            self.assertEqual(snapshot, {p.name: p.read_bytes() for p in directory.glob("*.sqlite3")})
