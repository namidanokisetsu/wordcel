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


def native_ocr_cases(root):
    if sys.platform not in ("win32", "darwin"):
        return
    from PIL import Image, ImageDraw, ImageFont
    if sys.platform == "darwin":
        from wordcel.ocr.macos_vision import supported_languages, supports_language
    else:
        from wordcel.ocr.windows_native import supported_languages, supports_language
    fonts = HERE / "resources/fonts"
    supported = supported_languages()
    for language, text, visible in [("en", "run", "Move quickly"), ("tr", "kitap", "Ciltli veya ciltsiz sayfalar."), ("ja", "日本", "Japan")]:
        system = supports_language(language, supported)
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
        db.execute("INSERT INTO android VALUES (1,'fixture.wav','Voice',?)", (data.getvalue(),))
    settings = {"audio": {"ja": {"path":str(path), "names":["Voice"], "enabled":["Voice"]}}}
    (root / "settings.json").write_text(json.dumps(settings), encoding="utf-8")
    return data.getvalue()


def check_settings(command, root, library, env):
    from PyQt6.QtCore import QSettings, QSize
    from wordcel.config.profiles import profile_ids, dictionary_preferences
    from wordcel.anki import load_settings
    source = root / "backup.ini"
    settings = QSettings(str(source), QSettings.Format.IniFormat)
    name = '日本語 "Game", A'
    for k,v in {"profile":"game", "corner_size":QSize(509,716), "profile_order":["tr","game"], "removed_profiles":["ar"],
                "profiles/tr/language":"tr", "profiles/tr/popup/back_shortcut":"",
                "profiles/game/language":"ja","profiles/game/name":name, "profiles/game/target":"en",
                "profiles/game/scan_bindings":"ctrl+shift,mouse5",
                "profiles/game/selected_text":True, "profiles/game/headword_furigana":True,
                "profiles/game/font_family":"Noto Sans JP","profiles/game/font_size_header":24,
                "connections/anki/test/endpoint":"http://127.0.0.1:8765","connections/anki/test/api_key":"fixture",
                "profiles/game/anki/connection":"test","profiles/game/anki/enabled":True,
                "profiles/game/anki/deck":"Test::Cards","profiles/game/anki/model":"Basic",
                "profiles/game/anki/fields":json.dumps({"Front":"expression","Back":"glossary"}),
                "profiles/game/anki/tags":"one two","profiles/game/anki/duplicate_scope":"decks",
                "profiles/game/anki/duplicate_decks":json.dumps(["Test A","Test B"]),
                "profiles/game/anki/check_all_models":True,
                "profiles/game/shown_grammar_dictionaries":["A"],"profiles/game/hidden_examples_dictionaries":["B"],
                "profiles/game/audio_autoplay_mode":"lookup", "profiles/game/audio_volume":55,
                "profiles/game/snap_scrolling":False, "profiles/game/pinned_grammar":True,
                "profiles/game/preview_parts_of_speech":False, "profiles/game/buttons/copy":True,
                "profiles/game/buttons/audio_sentence":True, "profiles/game/buttons/audio":False,
                "profiles/game/buttons/translate":False, "profiles/game/buttons/close":False,
                "profiles/game/scale":120, "profiles/game/theme_name":"Tokyo Night",
                "profiles/game/popup/back_shortcut":"Ctrl+Alt+J",
                "profiles/game/hotkey":"<ctrl>+<shift>+d","profiles/game/copy_hotkey":"<ctrl>+<shift>+x",
                "profiles/game/translation":json.dumps(dict(provider="server", profile="compact", backend="automatic",keep_warm=True)),
                "profiles/game/translation_hotkey":"","profiles/game/hover_hotkey":"<f8>",
                "profiles/game/copy_hover_hotkey":"<f9>",
                "profiles/game/dictionaries/order":["A","B"], "profiles/game/dictionaries/disabled":["B"]}.items():
        settings.setValue(k,v)
    settings.sync()
    original = source.read_bytes()
    target, report = root / "migrated", root / "migrated.json"
    args = [*command, "--library",library,"--data-dir",target,"--import-settings",source,
            "--paint-report",report,"--query","nihon"]
    subprocess.run(args,cwd=root,env=env,check=True,timeout=45,stdin=subprocess.DEVNULL)
    path = target / "settings.json"
    saved = path.read_bytes()
    data = json.loads(saved)
    assert data["scanKeys"]["game"]["hold"]=="Control+Shift,Mouse5"
    assert data["cornerSize"] == [509,716]
    assert data["profileOrder"] == list(profile_ids(settings)) and data["deleted"] == {"ar":True}
    assert data["dictionaries"]["game"] == dictionary_preferences(settings,"game")
    assert data["shortcuts"]["game"]["back"] == "Control+Alt+KeyJ" and not data["shortcuts"]["tr"]["back"]
    keys = data["shortcuts"]["game"]
    assert (keys["search"],keys["grab"],keys["translate"],keys["hover"],keys["copyHover"]) == (
        "Control+Shift+KeyD","Control+Shift+KeyX","","F8","F9")
    translation = data["translation"]["game"]
    assert translation["enabled"] and translation["keep_warm"] and translation["auto_start"]
    assert translation["provider"] == "server" and translation["profile"] == "compact"
    game = data["profiles"]["game"]
    assert not game["selection"] and game["automaticSelection"] and game["name"] == name
    a = load_settings(settings,"game")
    assert game["anki"] == dict(enabled=a.enabled, endpoint=a.endpoint, key=a.api_key, deck=a.deck,
        model=a.model, fields=a.fields, tags=list(a.tags), allow=a.duplicate_action=="allow",
        duplicates=dict(scope=a.duplicate_scope, decks=list(a.duplicate_decks), all_models=a.check_all_models))
    playback = data["audio"]["game"]["playback"]
    assert playback["volume"] == 55 and playback["autoplay"] == "lookup"
    display = game["display"]
    assert display["sentenceAudioButton"] and not display["wordAudioButton"]
    assert display["ankiButton"] and display["backButton"] and not display["translateButton"] and not display["closeButton"]
    assert display["pinnedGrammar"] and not display["previewGrammar"] and display["copyButton"]
    assert not display["previewPartsOfSpeech"] and display["pinnedPartsOfSpeech"]
    assert display["shownGrammar"] == ["A"] and display["hiddenExamples"] == ["B"] and not display["snapScrolling"]
    style = display["appearance"]
    assert (style["theme"], style["font"], style["headingSize"],style["scale"]) == ("Tokyo Night","Noto Sans JP",24,120)
    page = json.loads(report.read_bytes())
    assert page["language"] == "game" and page["ruby"] == ["にほん"], page
    assert subprocess.run(args,cwd=root,env=env,timeout=15,stdin=subprocess.DEVNULL,stderr=subprocess.PIPE).returncode
    assert original == source.read_bytes() and saved == path.read_bytes()
    print("Qt profile import, Japanese lookup and overwrite protection passed",flush=True)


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
        preset = dict(html='<div><slot name="dictionaries"></slot></div><slot name="headword"></slot>', css="")
        layouts = {"tr": dict(selected="Reading", presets={"Reading": preset})}
        display = {"pinnedGrammar": True, "pinnedInflections": True}
        (root / "settings.json").write_text(json.dumps(dict(layouts=layouts, profiles={"tr":{"display":display}})))
        report = root / "paint.json"
        cases = [
                ("tr", "kitaplar", ["kitap", "plural", "TDK", "book", "Masada bir kitap var."]),
                ("tr", "kitabımızdan", ["kitap", "TDK", "book", "-ımız 1pl possessive", "-dan ablative"]),
                ("tr", "resim", ["picture"]),
                ("ar", "كتاب", ["كِتَاب", "book (English)", "هذا كتاب. Example."]),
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
                settings = {"history": {"enabled": True}, "startup": profile, "active": "ar", "custom": [profile], "serial": 1,
                            "profiles": {profile: {"language": language, "name": "Game", "display":{"headwordFurigana": True}, "target": "ja" if language == "en" else "en"}}}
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
            history = root / "history.sqlite3"
            if text == "race" or image:
                with closing(sqlite3.connect(history)) as db:
                    assert db.execute("SELECT form, context, start, end FROM encounters").fetchall() == [("race", "race", 0, 4)]
            else:
                assert not history.exists(), "Unexpected history recording"
            page = json.loads(report.read_bytes())
            assert "error" not in page, page
            if text == "kitaplar":
                assert page["layout"] == "Reading" and page["text"].startswith("TDK"), page
            if text == "nihon":
                clip = page["playback"]
                assert clip.get("ended") and clip["source"] == "Voice" and abs(clip["duration"] - .1) < .001, clip
                print("Japanese reading, muted WAV decoding and playback completion passed", flush=True)
            assert page["query"] == text[slice(*span)] and page["language"] == profile, page
            assert page["ids"] == [e["id"] for e in expected["entries"]], page
            if language == "ja":
                assert page["ruby"] == (["にほん"] if hover or image else []), page
                assert page["kanji"] == ["日", "本"], page
                assert page["pitch"] == [["に", "mora"], ["ほ", "mora high drop"], ["ん", "mora"]], page
                assert "#1,234" in page["text"] and "にほん [2]" in page["text"], page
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
        check_settings(command, root, packs, env)
        profiles = root / "all"
        profiles.mkdir()
        config = {"profileOrder":["turkish","ja","second"], "active":"ja",
                  "profiles":{"turkish":{"language":"tr"}, "second":{"language":"tr"}, "ja":{"searchAll":True}}}
        path = profiles / "settings.json"
        path.write_text(json.dumps(config))
        for word, owner in [("kitaplar","turkish"),("nihon","ja")]:
            report.unlink(missing_ok=True)
            subprocess.run([*command,"--data-dir",profiles,"--library",packs,"--query",word,
                            "--paint-report",report],cwd=root,env=env,check=True,timeout=45,stdin=subprocess.DEVNULL)
            page = json.loads(report.read_bytes())
            assert page["active"] == "ja" and page["language"] == owner and page["ids"], page
            if word == "kitaplar":
                assert page["matches"] == ["turkish","second"] and "book" in page["text"], page
            assert json.loads(path.read_bytes())["active"] == "ja"
        print("Cross-profile fallback and active profile retention passed",flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path)
    smoke(parser.parse_args().app.resolve())
