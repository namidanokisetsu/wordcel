"""Stage verified Turkish OCR resources for Windows and macOS."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import shutil
from tempfile import TemporaryDirectory

import yaml


def verified(path, digest):
    data = path.read_bytes()
    if sha256(data).hexdigest() != digest:
        raise ValueError(f"Unexpected OCR resource: {path.name}")
    return data


def stage_models(export, license_path, stage):
    for key, digest in {
        "det": "049d5107f028a88efb9c96857ab72af847f0be7aeb413285669a84cf00b8f973",
        "rec": "14a9e7d184b186fe9c0551737e0bfe53d0a3afee97806a0eeafc6565fc732a1d",
    }.items():
        data = verified(export / f"PP-OCRv6_small_{key}/inference.onnx", digest)
        (stage / f"{key}.onnx").write_bytes(data)
    config = verified(export / "PP-OCRv6_small_rec/inference.yml",
        "ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1")
    labels = yaml.safe_load(config)["PostProcess"]["character_dict"]
    (stage / "alphabet.json").write_text(json.dumps(["", *labels, " "]), encoding="utf-8")
    (stage / "PaddleOCR-LICENSE.txt").write_text(
        "PaddleOCR PP-OCRv6 small detection and recognition models, converted to ONNX.\n"
        "https://github.com/PaddlePaddle/PaddleOCR/tree/v3.7.0\n\n" +
        license_path.read_text(encoding="utf-8"), encoding="utf-8")


def prepare(export, runtime, license_path, output):
    output.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=output.parent) as temp:
        stage = Path(temp) / "paddle"
        stage.mkdir()
        (stage / "onnxruntime.dll").write_bytes(verified(runtime / "capi/onnxruntime.dll",
            "443c0065fcdba17618ddef05050308f4b471893c5c7da0337d6957c9073ad8a7"))
        stage_models(export, license_path, stage)
        shutil.copyfile(runtime / "LICENSE", stage / "ONNX-Runtime-LICENSE.txt")
        shutil.copyfile(runtime / "ThirdPartyNotices.txt", stage / "ThirdPartyNotices.txt")
        if output.exists():
            if all((output / file.name).read_bytes() == file.read_bytes() for file in stage.iterdir()):
                return
            raise ValueError("Existing OCR stage differs. Choose a new output directory.")
        stage.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("export", "runtime", "license_path", "output"):
        parser.add_argument(name, type=Path)
    prepare(**vars(parser.parse_args()))
