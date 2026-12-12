"""Exercise the same native recognizer on the same pixels through both adapters."""
from dataclasses import asdict
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parents[1]
ROOT = HERE.parents[1]
REFERENCE = ROOT / "build/parity-reference"
sys.path.insert(0, str(REFERENCE / "src"))
if sys.platform == "darwin":
    from wordcel.ocr import macos_vision as native
else:
    from wordcel.ocr import windows_native as native


def main():
    assert Path(native.__file__).resolve().is_relative_to(REFERENCE)
    languages = native.supported_languages()
    selected = sys.argv[1] if len(sys.argv) > 1 else None
    if not selected:
        print("Available native OCR packs", languages, flush=True)
    fonts = HERE / "resources/fonts"
    count = 0
    with TemporaryDirectory() as temp:
        path = Path(temp) / "sample.png"
        for code, text in [("en", "one book, one picture"), ("ja", "日本語を勉強する。"),
                           ("tr", "Masada bir kitap var."), ("ru", "Слово и книга")]:
            if selected and code != selected:
                continue
            if not native.supports_language(code, languages):
                continue
            if sys.platform == "darwin" and not selected:
                # Release Vision model state between languages while retaining both scans in one process.
                subprocess.run([sys.executable, "-X", "utf8", __file__, code], check=True, timeout=120)
                count += 1
                continue
            image = Image.new("RGB", (850, 150), "white")
            font = ImageFont.truetype(fonts / ("NotoSansJP.ttf" if code == "ja" else "NotoSans.ttf"), 52)
            ImageDraw.Draw(image).text((40, 20), text, fill="black", font=font)
            image.save(path)
            if sys.platform == "darwin":
                scan = lambda image: native.recognize(image, code)
                reader = "wordcel-lookup"
            else:
                scan = native.WindowsOCR(code).scan
                reader = "wordcel-lookup.exe"
            output = subprocess.check_output([HERE / "target/release" / reader, "--ocr", code, path, path],
                                             encoding="utf-8", timeout=45)
            rows = output.splitlines()
            assert len(rows) == 2
            for line in rows:
                expected = [asdict(p) for p in scan(image)]
                assert expected
                for paragraph in expected:
                    del paragraph["source_lines"]
                    for word in paragraph["words"]:
                        del word["separator"]
                actual = json.loads(line)
                assert actual == expected, (actual, expected)
            print(code, "cold and repeated OCR matched", ascii(actual[0]["full_text"]))
            count += 1
    if not count:
        raise RuntimeError("No matching installed OCR language pack")
    if sys.platform == "darwin" and selected:
        # PyObjC can trap during interpreter teardown after both Vision comparisons.
        sys.stdout.flush()
        sys.stderr.flush()
        os._exit(0)


if __name__ == "__main__":
    main()
