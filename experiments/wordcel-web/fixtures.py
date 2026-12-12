"""Reproducible, synthetic Yomitan packs for the desktop comparison."""
import json
import os
from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile, ZipInfo

from parity.reference import HERE, use_reference

use_reference()
from wordcel.dictionary.library import import_yomitan


READER = HERE / "target/release" / (
    "wordcel-lookup.exe" if os.name == "nt" else "wordcel-lookup")


def term(word, glosses, reading="", rules=""):
    return [word, reading, "", rules, 0, glosses, 0, ""]


def node(tag, content, kind=""):
    return {"tag": tag, "content": content, "data": {"content": kind}}


def book(gloss, example):
    return {"type": "structured-content", "content": [
        node("span", "noun", "part-of-speech-info"), node("span", "countable", "tag"), gloss,
        node("div", example, "examples"),
    ]}


RUN = {"type": "structured-content", "content": node("ol", [
    node("li", ["Move quickly on foot.", node("div", "We run every morning.", "examples")]),
    node("li", ["Operate.", node("ol", [node("li", "Operate a machine.")])]),
], "glosses")}

PACKS = [
    ("English Wiktionary", "en", "tr", [term("run", [RUN], rules="v")]),
    ("English Forms", "en", "tr", [term("ran", [["run", ["past"]]])]),
    ("Turkish Forms", "tr", "en", [term("kitaplar", [["kitap", ["plural"]]])]),
    ("TDK", "tr", "en", [term("kitap", [book("Ciltli veya ciltsiz sayfalar.", "Masada bir kitap var.")], rules="n"),
                        term("koşmak", ["race"]), term("yarışmak", ["race"]),
                        term("resim", [{"type": "structured-content", "content": [
                            "picture", {"tag": "img", "path": "images/picture.png", "alt": "Picture"}]}])]),
    ("Turkish Wiktionary", "tr", "en", [term("kitap", [book("book", "Bu kitabı okudum.")]), term("yazmak", [
        "to write", {"type": "structured-content", "content": node("details", [
            node("summary", "Usage"), "Bir mektup yazmak."])}, *[f"Sense {n}." for n in range(3, 41)]
    ], rules="v")]),
    ("Japanese", "ja", "en", [term("日本", ["Japan"], "にほん")]),
    ("Arabic", "ar", "en", [term("كتاب", ["book (English)", "هذا كتاب. Example."], "كِتَاب")]),
]


def create_library(directory, importer=import_yomitan, *, extra_meta=()):
    with TemporaryDirectory() as tmp:
        for title, source, target, entries in PACKS:
            path = Path(tmp) / "pack.zip"
            files = {"index.json": {"title": title, "format": 3, "revision": "fixture-1",
                                    "sourceLanguage": source, "targetLanguage": target},
                     "term_bank_1.json": entries}
            if source == "ja":
                files["kanji_bank_1.json"] = [
                    ["日", "ニチ ジツ", "ひ", "", ["day", "sun"], {"strokes": "4"}],
                    ["本", "ホン", "もと", "", ["book"], {"strokes": "5"}]]
                files["term_meta_bank_1.json"] = [
                    ["日本", "freq", 1234],
                    ["日本", "pitch", {"reading": "にほん", "pitches": [{"position": 2}]}], *extra_meta]
            with ZipFile(path, "w") as archive:
                for name, value in files.items():
                    archive.writestr(ZipInfo(name), json.dumps(value, ensure_ascii=False).encode())
                if title == "TDK":
                    from PIL import Image, ImageDraw
                    image = Image.new("RGB", (48, 32), "#d6ebfb")
                    ImageDraw.Draw(image).polygon([(0, 32), (19, 7), (42, 32)], fill="#288057")
                    with BytesIO() as data:
                        image.save(data, format="PNG")
                        archive.writestr(ZipInfo("images/picture.png"), data.getvalue())
            importer(path, directory)
