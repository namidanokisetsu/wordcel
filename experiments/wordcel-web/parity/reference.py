"""Use the pinned checkout for developer tools, including local editable environments."""
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parents[1]
REFERENCE_DIR = HERE.parents[1] / "build/parity-reference"
REFERENCE = "d3a356e57b88cfae3e7de9c0c7cbac5bbcf4cb43"


def use_reference():
    git = ["git", "-C", REFERENCE_DIR]
    if (not REFERENCE_DIR.is_dir()
            or subprocess.check_output([*git, "rev-parse", "HEAD"], text=True).strip() != REFERENCE
            or subprocess.check_output([*git, "status", "--porcelain", "--", "src"])):
        raise RuntimeError(f"Expected clean checkout of {REFERENCE} in {REFERENCE_DIR}")
    sys.path.insert(0, str(REFERENCE_DIR / "src"))
