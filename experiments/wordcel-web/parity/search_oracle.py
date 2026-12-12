"""Replay the popup's Search calls under the reference checkout's PYTHONPATH."""
from contextlib import closing
from dataclasses import asdict
import json
import os
from pathlib import Path
import sys

import wordcel.dictionary.search
from wordcel.dictionary.search import SearchEngine


if __name__ == "__main__":
    assert Path(wordcel.dictionary.search.__file__).resolve().is_relative_to(Path(os.environ["PYTHONPATH"]).resolve())
    results = []
    with closing(SearchEngine(sys.argv[1])) as engine:
        for preferences, text, options in json.load(sys.stdin):
            engine.library.set_preferences(preferences)
            results.append(asdict(engine.search(text, **options)))
    json.dump(results, sys.stdout)
