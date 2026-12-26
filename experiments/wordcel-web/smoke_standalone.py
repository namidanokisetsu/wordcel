"""Launch the standalone application and compare its painted page with reference lookup."""
import argparse
import io
import json
import wave
import os
import sqlite3
from contextlib import closing
from pathlib import Path
from itertools import chain
import subprocess
import sys
from tempfile import TemporaryDirectory

from fixtures import create_library, import_yomitan
from parity.reference import HERE, REFERENCE_DIR


def system_languages():
    if sys.platform == "darwin":
        from wordcel.ocr.macos_vision import supported_languages, supports_language
    else:
        from wordcel.ocr.windows_native import supported_languages, supports_language
    supported = supported_languages()
    return lambda language: supports_language(language, supported)


def native_ocr_cases(root):
    if sys.platform not in ("win32", "darwin"):
        return
    from PIL import Image, ImageDraw, ImageFont
    fonts = HERE / "resources/fonts"
    supported = system_languages()
    for language, text, visible in [("en", "run", "Move quickly"), ("tr", "kitap", "Ciltli veya ciltsiz sayfalar."), ("ja", "日本", "Japan")]:
        system = supported(language)
        paddle = language == "tr" and os.getenv("WORDCEL_PADDLE_MODELS")
        if not (system or paddle):
            continue
        path = root / f"{language}.png"
        font = ImageFont.truetype(fonts / ("NotoSansJP.ttf" if language == "ja" else "NotoSans.ttf"), 58)
        image = Image.new("RGB", (380, 150), "white")
        ImageDraw.Draw(image).text((40, 20), text, fill="black", font=font)
        image.save(path)
        if system:
            yield language, text, [visible], path
        if paddle:
            other = path.with_stem("paddle")
            other.write_bytes(path.read_bytes())
            yield language, text, [visible], other


def recording(root):
    data = io.BytesIO()
    with wave.open(data, "wb") as clip:
        clip.setparams((1, 2, 8000, 0, "NONE", ""))
        clip.writeframes(bytes(1600))
    path = root / "android.db"
    with closing(sqlite3.connect(path)) as db, db:
        db.execute("CREATE TABLE entries(id INTEGER PRIMARY KEY, expression, reading, source, file)")
        db.execute("CREATE TABLE android(id INTEGER PRIMARY KEY, file, source, data)")
        db.execute("INSERT INTO entries VALUES (1,'日本','にほん','Voice','fixture.wav')")
        db.execute("INSERT INTO entries VALUES (2,'日本','にっぽん','Missing','wrong.wav')")
        db.execute("INSERT INTO android VALUES (1,'fixture.wav','Voice',?)", (data.getvalue(),))
        db.execute("INSERT INTO android VALUES (2,'wrong.wav','Missing',?)", (data.getvalue(),))
    settings = {"audio": {"ja": {"path":str(path), "names":["Missing", "Voice"], "preferred":"Missing"}}}
    (root / "settings.json").write_text(json.dumps(settings), encoding="utf-8")
    return data.getvalue()


def smoke(app):
    with TemporaryDirectory(ignore_cleanup_errors=True) as temp:
        root = Path(temp)
        packs = root / "reference"
        imports = []

        def prepare(path, directory):
            target = root / f"dictionary {len(imports)}.zip"
            target.write_bytes(path.read_bytes())
            imports.extend(["--import", str(target)])
            import_yomitan(target, directory)

        create_library(packs, prepare)
        report = root / "paint.json"
        cases = [
                ("tr", "kitaplar", ["kitap", "TDK", "book", "Masada bir kitap var."]),
                ("tr", "kitabımızdan", ["kitap", "TDK", "book"]),
                ("tr", "resim", ["picture"]),
                ("ar", "كتاب", ["كِتَاب", "book (English)", "هذا كتاب."]),
                ("ja", "nihon", ["日本", "Japan"]),
                ("ja", "前日本へ", ["日本", "Japan"]),
                ("tr", "race", ["koşmak", "yarışmak"])]
        for language, text, visible, image in chain(((*case, None) for case in cases), native_ocr_cases(root)):
            request = dict(kind="search", foreign=language, partner="en", text="kitap" if text == "kitabımızdan" else text, exact_only=False,
                           romaji=True, max_length=25, morphology=False)
            hover = text == "前日本へ"
            if hover or image:
                request = dict(kind="pointed", language=language, text=text, offset=int(hover), vertical=hover,
                               limit=25, morphology=False)
            expected = json.loads(subprocess.check_output(
                [sys.executable, HERE / "parity/library_oracle.py", packs], input=json.dumps(request),
                encoding="utf-8", env=dict(os.environ, PYTHONPATH=str(REFERENCE_DIR / "src"))))
            if text == "kitabımızdan":
                expected["matched_length"] = len(text)
            report.unlink(missing_ok=True)
            args = ["--data-dir", str(root), "--paint-report", str(report)]
            profile = language
            if text == "nihon":
                recording(root)
            if hover or image:
                profile = "profile-1"
                settings = {"startup": "ar", "active": profile, "profileOrder": [profile], "serial": 1,
                            "profiles": {profile: {"language": language, "name": "Game", "target": "ja" if language == "en" else "en"}}}
                if image:
                    settings["profiles"][profile]["paddle"] = image.stem == "paddle"
                    print(f"OCR image {image.name}", flush=True)
                (root / "settings.json").write_text(json.dumps(settings), encoding="utf-8")
            else:
                args.extend(["--profile", language])
            args.extend(["--ocr-image", str(image), "60", "70"] if image else ["--query", text])
            if hover or image:
                if hover:
                    args.extend(["--hover", "--vertical", "--offset", "1"])
                hit, expected = expected
                span = [hit["start"], hit["end"]]
            else:
                span = [0, expected["matched_length"]]
            env = {k: v for k, v in os.environ.items()
                   if not k.upper().startswith(("PYTHON", "VIRTUAL_ENV", "WORDCEL_", "CONDA_"))}
            env["PATH"] = str(root / "empty-path")
            command = [app]
            if app.suffix == ".app":
                # Exercise Launch Services and direct launches with no interpreter on PATH.
                command = (["/usr/bin/open", "-n", "-W", app, "--args"] if imports
                           else [app / "Contents/MacOS/wordcel"])
            subprocess.run([*command, *args, *imports], cwd=root, env=env, check=True, timeout=45,
                           stdin=subprocess.DEVNULL)
            imports.clear()
            assert not (root / "history.sqlite3").exists()
            page = json.loads(report.read_bytes())
            assert "error" not in page, page
            if text == "nihon":
                clip = page["playback"]
                assert clip.get("ended") and clip["source"] == "Voice" and abs(clip["duration"] - .1) < .001, clip
                print("Japanese reading, muted WAV decoding and playback completion passed", flush=True)
            assert page["query"] == text[slice(*span)] and page["language"] == profile, page
            assert page["ids"] == [e["id"] for e in expected["entries"]], page
            if language == "ja":
                assert page["ruby"] == ["にほん"], page
                assert page["kanji"] == ["日", "本"], page
                assert page["pitch"] == [["に", "mora"], ["ほ", "mora high drop"], ["ん", "mora"]], page
                assert "#1,234" in page["text"] and "[2]" in page["text"], page
            if language == "ar":
                assert page["headings"] == [["كِتَاب", "rtl"]], page
                assert page["senses"] == ["ltr", "rtl"], page
            if image and language == "tr":
                assert "TDK" not in page["text"] and "book" not in page["text"], page
            if text == "resim":
                assert page["images"] == [["Picture", 48, 32]], page
            assert page["span"] == span, page
            assert all(value in page["text"] for value in visible), page
            print(f"{language} {text!a}: ordered IDs, source span and painted definition passed", flush=True)
        profiles = root / "all"
        profiles.mkdir()
        config = {"profileOrder":["turkish","ja","second"], "active":"ja",
                  "profiles":{"turkish":{"language":"tr"}, "second":{"language":"tr"}, "ja":{"searchAll":True}}}
        path = profiles / "settings.json"
        path.write_text(json.dumps(config))
        for word in ("kitaplar", "nihon"):
            report.unlink(missing_ok=True)
            subprocess.run([*command,"--data-dir",profiles,"--library",packs,"--query",word,
                            "--paint-report",report],cwd=root,env=env,check=True,timeout=45,stdin=subprocess.DEVNULL)
            page = json.loads(report.read_bytes())
            assert page["active"] == page["language"] == "ja", page
            if word == "kitaplar":
                assert not page["ids"] and page["offerOtherProfiles"], page
            else:
                assert page["ids"] and not page["offerOtherProfiles"], page
            assert json.loads(path.read_bytes())["active"] == "ja"
        print("Search stays in the active profile and offers other profiles on a miss",flush=True)


def bundled_smoke(app):
    binary = app / "Contents/MacOS/wordcel" if app.suffix == ".app" else app
    packages = app / "Contents/Resources" if app.suffix == ".app" else app.parent / "resources"
    assert sorted(p.name for p in (packages / "dictionaries").glob("*.zip")) == [
        "wty-ja-en.zip", "wty-tr-en.zip"
    ]
    with TemporaryDirectory(ignore_cleanup_errors=True) as temp:
        root = Path(temp)
        report = root / "report.json"
        for language, word in [("tr", "kitaplar"), ("ja", "食べました")]:
            directory = root / language
            env = dict(os.environ, WORDCEL_SMOKE_SETUP=language)
            args = [binary, "--data-dir", directory, "--paint-report", report]
            subprocess.run([*args, "--query", word], cwd=root, env=env, check=True, timeout=100)
            page = json.loads(report.read_bytes())
            assert (page["active"] == language and page["ids"]
                    and any(dictionary[0] == f"wty-{language}-en" for dictionary in page["css"])), page
            print(f"{language} offline Quick Setup and inflected lookup passed", flush=True)
            if language != "tr":
                continue
            if app.suffix == ".app" or (packages / "paddle/rec.onnx").is_file():
                line = "Merhaba, bugün nasılsın? Umarım her şey yolundadır."
                report.unlink()
                subprocess.run([*args, "--query", line], cwd=root,
                               env=dict(os.environ, WORDCEL_SMOKE_VOICE="line"),
                               check=True, timeout=90)
                page = json.loads(report.read_bytes())
                clip = page["playback"]
                assert line in page["text"] and clip.get("ended") and clip["source"] == "EMA Lightning" and clip["duration"] > 1, page
                assert clip["highlighted"] == line and clip["highlightCleared"], clip
                print("Turkish sentence playback with EMA Lightning passed", flush=True)
            if not (packages / "paddle/rec.onnx").is_file():
                continue
            from PIL import Image, ImageDraw, ImageFont
            font = ImageFont.truetype(HERE / "resources/fonts/NotoSans.ttf", 58)
            settings = directory / "settings.json"
            config = json.loads(settings.read_bytes())
            supports_system = system_languages()
            for word, paddle in [("su", False), ("kitap", True)]:
                if not paddle and not supports_system("tr"):
                    print("Turkish system OCR is unavailable on this host", flush=True)
                    continue
                image = root / f"{word}.png"
                pixels = Image.new("RGB", (380, 150), "white")
                ImageDraw.Draw(pixels).text((40, 20), word, fill="black", font=font)
                pixels.save(image)
                config.setdefault("profiles", {}).setdefault("tr", {})["paddle"] = paddle
                settings.write_text(json.dumps(config), encoding="utf-8")
                env = dict(os.environ, WORDCEL_SMOKE_VOICE="default")
                report.unlink(missing_ok=True)
                subprocess.run([*args, "--ocr-image", image, "55", "70"], cwd=root, env=env, check=True, timeout=90)
                page = json.loads(report.read_bytes())
                assert page["query"] == word and page["ids"], page
                clip = page["playback"]
                assert clip.get("ended") and clip["source"] == "EMA Lightning" and clip["duration"] > .05, clip
                print(f"Turkish {'PaddleOCR' if paddle else 'system OCR'} to EMA Lightning passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    parser.add_argument("--bundled", action="store_true")
    args = parser.parse_args()
    smoke(args.app.resolve())
    if args.bundled:
        bundled_smoke(args.app.resolve())
