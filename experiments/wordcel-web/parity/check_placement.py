"""Replay the Rust host's placement against the pinned Qt implementation with rust-anything."""
import argparse
import ast
from itertools import product
import json
import os
from pathlib import Path
import random
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from parity.reference import REFERENCE


def cases():
    for area in ([0, 0, 1920, 1040], [-1477, 42, 1477, 895], [1280, -900, 1080, 875], [0, 0, 21, 17]):
        x, y, w, h = area
        for vertical, down, (fx, fy), source in product(
            (False, True), (False, True), ((0, 0), (1, 1), (.5, .5), (.25, .75), (.75, .25)),
            ([], area, [x + w // 4, y + h // 4, max(1, w // 8), max(1, h // 6)]),
        ):
            point = [x + int((w - 1) * fx), y + int((h - 1) * fy)]
            for mode in ("more_room", *(("left", "right") if vertical else ("above", "below"))):
                yield [point, [482, 96], [482, 340], area, mode, vertical, down, source]
    randomizer = random.Random(217)
    for _ in range(512):
        x, y = (randomizer.randint(-4000, 4000) for _ in range(2))
        w, h = (randomizer.randint(1, 4000) for _ in range(2))
        point = [x + randomizer.randrange(w), y + randomizer.randrange(h)]
        size = [randomizer.randint(1, 1500), randomizer.randint(1, 600)]
        expanded = [randomizer.randint(1, 1600), randomizer.randint(1, 1200)]
        source = [] if randomizer.randrange(2) else [*point, randomizer.randint(1, 120), randomizer.randint(1, 120)]
        mode = randomizer.choice(("left", "right", "above", "below", "more_room"))
        yield [point, size, expanded, [x, y, w, h], mode, bool(randomizer.randrange(2)),
               bool(randomizer.randrange(2)), source]
    base = [[50, 20], [480, 90], [480, 340], [0, 0, 1200, 900], "more_room", False, False, []]
    for vertical in (False, True):
        area = [-750, -601, 600, 600]
        for coordinate in (299, 300, 301, 114, 115, 116):
            point = [area[0] + coordinate, area[1] + coordinate]
            for gap in (7, 8, 9):
                source = [area[0] + gap, area[1] + gap, 600 - 2 * gap, 600 - 2 * gap]
                for down in (True, False):
                    yield [point, [92, 63], [100, 101], area, "left" if vertical else "above", vertical, down, source]
            yield [point, [92, 63], [100, 100], area, "left" if vertical else "above", vertical, False, []]
    for index, bad in ((0, [0]), (0, [2**31, 1]), (1, [1, 0]), (2, [0, 1]),
                       (3, [0, 0, 0, 1]), (3, [2**31 - 1, 0, 2, 1]), (7, [-1, -3, 0, 0])):
        yield [*base[:index], bad, *base[index + 1:]]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", type=Path, default=ROOT / "build/parity-reference")
    parser.add_argument("--tool", default="rust-anything")
    args = parser.parse_args()
    ref = args.reference.resolve()
    if subprocess.check_output(["git", "-C", ref, "rev-parse", "HEAD"], text=True).strip() != REFERENCE:
        parser.error(f"Reference checkout must be at {REFERENCE}")
    subprocess.run(["git", "-C", ref, "diff", "--quiet", "HEAD", "--", "src/wordcel"], check=True)
    build = ROOT / "build"
    build.mkdir(exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="placement-gate-", dir=build))
    print(f"Evidence: {work}", flush=True)
    source, bridge = work / "source", work / "bridge"
    source.mkdir()
    # Keep the actual Qt functions inside the analyzed unit so size and coverage measure the port.
    original = (ref / "src/wordcel/gui/popup_style.py").read_text(encoding="utf-8")
    functions = {"lookup_geometry", "expanded_geometry", "popup_position", "_lookup_edges"}
    constants = {"TEXT_BLOCK_GAP", "POPUP_GAP"}
    definitions = [ast.get_source_segment(original, node) for node in ast.parse(original).body
                   if isinstance(node, ast.FunctionDef) and node.name in functions
                   or isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name)
                   and node.targets[0].id in constants]
    assert len(definitions) == len(functions) + len(constants)
    adapter = (HERE / "placement_oracle.py").read_text(encoding="utf-8")
    (source / "placement_oracle.py").write_text(adapter.replace(
        "from wordcel.gui.popup_style import expanded_geometry, lookup_geometry", "\n\n".join(definitions)),
        encoding="utf-8")
    (source / "pyproject.toml").write_text('[project]\nname = "placement-oracle"\nversion = "0.1.0"\n')
    inputs = work / "inputs.jsonl"
    inputs.write_text("".join(json.dumps({"fn": "place", "args": row}) + "\n" for row in cases()))
    env = dict(os.environ, RUST_ANYTHING_PYTHON=sys.executable, PYO3_PYTHON=sys.executable,
               PYTHONPATH=os.pathsep.join((str(ref / "src"), os.environ.get("PYTHONPATH", ""))))

    def run(*command):
        subprocess.run([args.tool, *command], env=env, check=True)

    run("bridge", source, "placement_oracle.py", "--out", bridge, "--name", "placement-rs", "--end-state", "scaffold",
        "--keep", "popup_position: checked through lookup_geometry", "--keep", "lookup_geometry: Qt objects adapted by place",
        "--keep", "expanded_geometry: Qt objects adapted by place")
    run("record", bridge, "--inputs", inputs, "--count", "40", "--messages")
    shutil.copy(HERE.parent / "src/placement.rs", bridge / "src")
    shutil.copy(HERE / "placement_port.rs", bridge / "src/port.rs")
    subprocess.run(["cargo", "fmt", "--manifest-path", bridge / "Cargo.toml"], env=env, check=True)
    run("build", bridge)
    run("diff", bridge)
    run("bench", bridge)
    run("gate", bridge, "--held-out-seed", "137", "--held-out-cases", "200")


if __name__ == "__main__":
    main()
