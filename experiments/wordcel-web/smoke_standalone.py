"""Launch the standalone application and compare its painted page with reference lookup."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from fixtures import create_library
from test_standalone_library import HERE, REFERENCE_DIR


def smoke(app):
    with TemporaryDirectory(ignore_cleanup_errors=True) as temp:
        root = Path(temp)
        packs = root / "dictionaries"
        create_library(packs)
        report = root / "paint.json"
        for language, text, visible in [
                ("tr", "kitaplar", ["kitap", "TDK", "book", "Masada bir kitap var."]),
                ("tr", "kitabımızdan", ["kitap", "TDK", "book"]),
                ("ja", "nihon", ["日本", "Japan"]),
                ("tr", "race", ["koşmak", "yarışmak"])]:
            request = dict(kind="search", foreign=language, partner="en", text=text, exact_only=False,
                           romaji=True, max_length=25, morphology=text == "kitabımızdan")
            expected = json.loads(subprocess.check_output(
                [sys.executable, HERE / "parity/library_oracle.py", packs], input=json.dumps(request),
                encoding="utf-8", env=dict(os.environ, PYTHONPATH=str(REFERENCE_DIR / "src"))))
            report.unlink(missing_ok=True)
            args = ["--data-dir", str(root), "--profile", language, "--query", text, "--paint-report", str(report)]
            command = ["open", "-n", "-W", app, "--args"] if app.suffix == ".app" else [app]
            subprocess.run([*command, *args], check=True, timeout=45, stdin=subprocess.DEVNULL)
            page = json.loads(report.read_bytes())
            assert page["query"] == text and page["language"] == language, page
            assert page["ids"] == [e["id"] for e in expected["entries"]], page
            assert page["span"] == [0, expected["matched_length"]], page
            assert all(value in page["text"] for value in visible), page
            print(f"{language} {text!a}: ordered IDs, source span and painted definition passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    smoke(parser.parse_args().app.resolve())
