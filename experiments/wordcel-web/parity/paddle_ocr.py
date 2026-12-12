"""Compare local PP-OCRv6 line recognition and pointer targets with the pinned checkout."""
import argparse
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

import numpy as np
from PIL import Image, ImageDraw, ImageFont

from reference import HERE, REFERENCE, use_reference


def samples(root):
    font = ImageFont.truetype(HERE / "resources/fonts/NotoSans.ttf", 38)
    for angle in (0, 8, -14, 22, None):
        image = Image.new("RGB", (720, 260), "white")
        draw = ImageDraw.Draw(image)
        if angle is None:
            for x, y, text in [(28, 25, "Masada"), (28, 85, "bir kitap"),
                               (395, 25, "Bugün hava"), (395, 85, "çok güzel.")]:
                draw.text((x, y), text, font=font, fill="black")
        else:
            draw.text((156, 95), "Masada bir kitap var.", font=font, fill="black")
            image = image.rotate(angle, resample=Image.Resampling.BICUBIC, fillcolor="white")
        path = root / f"{angle}.png"
        image.save(path)
        yield path


def compare(models, executable):
    use_reference()
    from wordcel.ocr.paddle_worker import _engine
    from wordcel.ocr.context import paddle_paragraphs

    engine = _engine(models, False)
    with TemporaryDirectory() as temp:
        paths = list(samples(Path(temp)))
        rows = subprocess.check_output([executable, "--paddle", *paths]).splitlines()
        for path, row in zip(paths, rows, strict=True):
            with Image.open(path) as image:
                bgr = np.array(image)[:, :, ::-1].copy()
                expected = paddle_paragraphs(engine.predict(bgr), *image.size)
            assert expected, path
            for line, actual in zip(expected, json.loads(row), strict=True):
                assert line.full_text == actual["full_text"], (path, line.full_text, actual)
                for word, hit in zip(line.words, actual["words"], strict=True):
                    assert word.text == hit["text"], (path, word, hit)
                    box = hit["box"]
                    assert abs(word.box.center_x - box["center_x"]) <= box["width"] / 2, (path, word, box)
                    assert abs(word.box.center_y - box["center_y"]) <= box["height"] / 2, (path, word, box)
            print(REFERENCE, path.name, "text and word centers matched")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("models", type=Path)
    parser.add_argument("executable", type=Path)
    args = parser.parse_args()
    compare(args.models, args.executable)
