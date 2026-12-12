"""Exercise the same Windows recognizer on the same pixels through both adapters."""
from dataclasses import asdict
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parents[1]
ROOT = HERE.parents[1]
REFERENCE = ROOT / "build/parity-reference"
sys.path.insert(0, str(REFERENCE / "src"))
from wordcel.ocr import windows_native


def main():
    assert Path(windows_native.__file__).resolve().is_relative_to(REFERENCE)
    languages = windows_native.supported_languages()
    print("Available Windows OCR packs", languages)
    fonts = ROOT / "src/wordcel/resources/fonts"
    count = 0
    with TemporaryDirectory() as temp:
        path = Path(temp) / "sample.png"
        for code, text in [("en", "one book, one picture"), ("ja", "日本語を勉強する。"),
                           ("tr", "Masada bir kitap var."), ("ru", "Слово и книга")]:
            if not windows_native.supports_language(code, languages):
                continue
            image = Image.new("RGB", (850, 150), "white")
            font = ImageFont.truetype(fonts / ("NotoSansJP.ttf" if code == "ja" else "NotoSans.ttf"), 52)
            ImageDraw.Draw(image).text((40, 20), text, fill="black", font=font)
            image.save(path)
            recognizer = windows_native.WindowsOCR(code)
            output = subprocess.check_output([HERE / "target/release/wordcel-lookup.exe", "--ocr", code, path, path],
                                             encoding="utf-8", timeout=45)
            rows = output.splitlines()
            assert len(rows) == 2
            for line in rows:
                expected = [asdict(p) for p in recognizer.scan(image)]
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
        print("No matching installed Windows OCR language pack")


if __name__ == "__main__":
    main()
