"""Download checked model sources for the reference converter at build time."""
from pathlib import Path
import subprocess
import sys

from prepare_paddle import stage_models, verified

REVISIONS = {"det": "106c97591b235f607453300d9fc8c1cad1b25488",
             "rec": "bd619643acac4b9650c040234da8d944476ee3f1"}
FILES = {
    "PP-OCRv6_small_det/inference.json": "89240f689a4a77aad75ef55a8df0a15c8e1d4980a327d17e58f24bbadde5aeab",
    "PP-OCRv6_small_det/inference.pdiparams": "5043d4ccc8d63402ccea8feefcee4db57077431a873e78d2191836a178a492da",
    "PP-OCRv6_small_det/inference.yml": "193f435274bf9f0b5f71a929bbfbcf148282df7e633b34e7c373e8f44741b516",
    "PP-OCRv6_small_rec/inference.json": "f0bf53c853937a917affdd74467472167727f8ab0f0f7bded01c4a16c27e46e6",
    "PP-OCRv6_small_rec/inference.pdiparams": "406e1e689c9a7fbb04178007a3fe10cf852afe7bf8bb3bc6dbb9d532b13bd907",
    "PP-OCRv6_small_rec/inference.yml": "ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1"
}


def fetch(url, path, digest):
    path.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["curl", "--fail", "--silent", "--show-error", "--location", "--retry", "3",
                    "--max-time", "180", "--output", path, url], check=True)
    verified(path, digest)


def main(root):
    from tempfile import TemporaryDirectory
    from wordcel.scripts.export_turkish_ocr import export_models
    with TemporaryDirectory() as temp:
        sources = Path(temp)
        for relative, digest in FILES.items():
            name, file = relative.split("/")
            revision = REVISIONS[name.rsplit("_", 1)[1]]
            fetch(f"https://huggingface.co/PaddlePaddle/{name}/resolve/{revision}/{file}",
                  sources / relative, digest)
        fetch("https://raw.githubusercontent.com/PaddlePaddle/PaddleOCR/v3.7.0/LICENSE",
              root / "LICENSE", "3840c5c0c61c294264d2dd77b8777be6ddd90121ef4e0e64abcd22edea581d6e")
        export_models(sources, root / "export")
        stage_models(root / "export", root / "LICENSE", sources)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
