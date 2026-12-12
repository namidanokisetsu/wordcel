"""Alternate native and pinned imports in fresh libraries, excluding interpreter startup."""
import argparse
from contextlib import closing
from hashlib import file_digest
import json
from pathlib import Path
import os
import platform
import sqlite3
import statistics
import subprocess
import sys
from tempfile import TemporaryDirectory
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from fixtures import READER, import_yomitan
from parity.reference import HERE, REFERENCE


def measure(archive, directory, native):
    if not native:
        start = time.perf_counter()
        pack = import_yomitan(archive, directory)
        return pack, dict(elapsed_ms=round((time.perf_counter() - start) * 1000))
    result = subprocess.run([READER, "--import", directory, archive], check=True,
                            env=dict(os.environ, WORDCEL_TIMING="1"), capture_output=True, encoding="utf-8")
    line, = [line for line in result.stderr.splitlines() if line.startswith("import ")]
    return Path(result.stdout.strip()), {k: int(v) for k, v in (item.split("=") for item in line.split()[1:])}


def compare(packs):
    from itertools import zip_longest
    with closing(sqlite3.connect(packs["qt"])) as a, closing(sqlite3.connect(packs["rust"])) as b:
        for query in ("SELECT * FROM terms ORDER BY id", "SELECT * FROM metadata WHERE key != 'imported_at_ns' ORDER BY key"):
            if any(x != y for x, y in zip_longest(a.execute(query), b.execute(query))):
                raise ValueError(f"Different import results for {query}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--rounds", type=int, default=10)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("Use at least one pair")
    with args.archive.open("rb") as f:
        digest = file_digest(f, "sha256").hexdigest()
    samples = {"qt": [], "rust": []}
    revision = subprocess.check_output(["git", "-C", HERE, "rev-parse", "HEAD"], text=True).strip()
    for i in range(args.rounds):
        with TemporaryDirectory() as temp:
            packs = {}
            for name in (reversed(samples) if i % 2 else samples):
                packs[name], timing = measure(args.archive, Path(temp) / name, name == "rust")
                samples[name].append(timing)
            if i == 0:
                compare(packs)
    args.output.parent.mkdir(exist_ok=True, parents=True)
    args.output.write_text(json.dumps(dict(reference=REFERENCE, candidate=revision, archive_sha256=digest,
                                           platform=platform.platform(), samples=samples), indent=2), encoding="utf-8")
    for name, rows in samples.items():
        times = [r["elapsed_ms"] for r in rows]
        print(name, "median ms", statistics.median(times), "range", min(times), max(times))


if __name__ == "__main__":
    main()
