"""Compare encounter storage and reopening against the pinned application."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import unittest


def reference(path):
    from types import SimpleNamespace
    from wordcel.history import HistoryStore
    store = HistoryStore(path)
    for line in sys.stdin:
        item = json.loads(line)
        if "visit" in item:
            v = item["visit"]
            result = SimpleNamespace(source=v["language"], text=v["form"],
                                     entries=[SimpleNamespace(**entry) for entry in v["entries"]])
            store.record(result, v["context"], v["start"], v["end"], item["timestamp"])
        if "delete" in item:
            store.delete(item["delete"])
        if "before" in item:
            store.prune(1, item["before"] + 86400)
        rows, total = store.search(item.get("query", ""), item.get("language", ""), lambda: item.get("forms", ()))
        print(json.dumps(dict(rows=rows, total=total, languages=store.languages())))
    store.close()


def visit(stamp, term="猫", reading="ねこ", meaning="cat", language="ja"):
    word = dict(term=term, reading=reading, source="Words", language=language, definitions=[meaning, meaning],
                lookup_length=len(term))
    entries = [word]
    if len(term) > 1:
        entries.append(dict(word, term=term[0], lookup_length=1))
    return dict(timestamp=stamp, visit=dict(language=language, form=term, context=f"Test {term}!",
                                           start=5, end=5 + len(term), entries=entries))


class HistoryParity(unittest.TestCase):
    def test_roundtrip(self):
        from rust_library import READER
        from test_standalone_library import REFERENCE_DIR
        setup = [visit(1), visit(2), visit(3, "日本", "にほん", "Japan"), visit(4, "Straße", "", "road", "de"),
                 visit(5, "cat", "", "feline", "en"), visit(6, meaning="a cat")]
        search = [dict(query=q) for q in ["", "猫", "ネコ", "ねこ", "本", "cat", "test", "!", "strasse", "ＲＯＡＤ"]]
        search += [dict(query="cat", language="ja"), dict(query="cats", forms=["cat"]), dict(delete=1),
                   dict(before=5), dict(query="日本"), dict(before=7)]

        with tempfile.TemporaryDirectory() as tmp:
            left, right = Path(tmp) / "qt.db", Path(tmp) / "rust.db"

            def compare(items, a, b):
                def run(cmd):
                    data = "".join(json.dumps(item) + "\n" for item in items)
                    response = subprocess.check_output(cmd, input=data, encoding="utf-8",
                                                       env=dict(os.environ, PYTHONPATH=str(REFERENCE_DIR / "src")))
                    return [json.loads(row) for row in response.splitlines()]
                expected = run([sys.executable, "-X", "utf8", __file__, a])
                actual = run([READER, "--history", b])
                for item, x, y in zip(items, expected, actual, strict=True):
                    self.assertEqual(x, y, item)

            compare(setup, left, right)
            compare(search, right, left)


if __name__ == "__main__":
    reference(sys.argv[1])
