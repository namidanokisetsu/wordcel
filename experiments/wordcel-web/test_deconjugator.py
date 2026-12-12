import json
import os
from pathlib import Path
import subprocess
import sys
import unittest

from fixtures import REFERENCE
from rust_library import READER


class DeconjugatorTests(unittest.TestCase):
    def test_bundled_rules_against_reference(self):
        reference = Path(__file__).resolve().parents[2] / "build/parity-reference"
        sha = subprocess.check_output(["git", "-C", reference, "rev-parse", "HEAD"], text=True).strip()
        self.assertEqual(sha, REFERENCE)
        subprocess.run(["git", "-C", reference, "diff", "--quiet", "HEAD", "--", "src"], check=True)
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
        output = subprocess.check_output([sys.executable, "-c", oracle], cwd=reference, encoding="utf-8",
                                         env=dict(os.environ, PYTHONPATH=str(reference / "src")))
        expected = json.loads(output)
        requests = [json.dumps(dict(kind="deconjugate", text=text, packs=[], limit=0)) for text in expected]
        result = subprocess.run([READER], input="\n".join(["[]", *requests]) + "\n",
                                capture_output=True, check=True, encoding="utf-8")
        ready, *results = result.stdout.splitlines()
        self.assertIsNone(json.loads(ready))
        for (text, forms), line in zip(expected.items(), results, strict=True):
            with self.subTest(text=text):
                order = lambda f: (f["text"], f["tags"], f["process"])
                self.assertEqual(sorted(json.loads(line), key=order), sorted(forms, key=order))
