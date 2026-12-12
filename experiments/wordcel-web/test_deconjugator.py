import json
import os
import subprocess
import sys
import unittest

from fixtures import READER
from parity.reference import REFERENCE_DIR


class DeconjugatorTests(unittest.TestCase):
    def test_bundled_rules_against_reference(self):
        oracle = """
import json, sys
from dataclasses import asdict
from pathlib import Path
from wordcel.dictionary.deconjugator import Deconjugator
rules = json.loads(Path("src/wordcel/scripts/deconjugator.json").read_text(encoding="utf-8"))
engine = Deconjugator(rules)
cases = {"", "  ", " 行かなかった ", "読んでいる", "してください", "書けなかった", "食べられた"}
for rule in rules:
    if isinstance(rule, dict):
        endings = rule["con_end"]
        for ending in endings if isinstance(endings, list) else [endings]:
            cases.update((ending, "語" + ending))
json.dump({q: [asdict(f) for f in engine.deconjugate(q)] for q in sorted(cases)}, sys.stdout)
"""
        output = subprocess.check_output([sys.executable, "-c", oracle], cwd=REFERENCE_DIR, encoding="utf-8",
                                         env=dict(os.environ, PYTHONPATH=str(REFERENCE_DIR / "src")))
        expected = json.loads(output)
        requests = "".join(json.dumps(text) + "\n" for text in expected)
        result = subprocess.run([READER, "--deconjugate"], input=requests,
                                capture_output=True, check=True, encoding="utf-8")
        results = result.stdout.splitlines()
        for (text, forms), line in zip(expected.items(), results, strict=True):
            with self.subTest(text=text):
                order = lambda f: (f["text"], f["tags"], f["process"])
                self.assertEqual(sorted(json.loads(line), key=order), sorted(forms, key=order))
