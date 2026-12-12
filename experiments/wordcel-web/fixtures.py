"""Reproducible, synthetic Yomitan packs for the desktop comparison."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile, ZipInfo

from wordcel.dictionary.library import import_yomitan


REFERENCE = "d3a356e57b88cfae3e7de9c0c7cbac5bbcf4cb43"


def term(word, glosses, reading="", rules=""):
    return [word, reading, "", rules, 0, glosses, 0, ""]


def node(tag, content, kind=""):
    return {"tag": tag, "content": content, "data": {"content": kind}}


RUN = {"type": "structured-content", "content": node("ol", [
    node("li", ["Move quickly on foot.", node("div", "We run every morning.", "examples")]),
    node("li", ["Operate.", node("ol", [node("li", "Operate a machine.")])]),
], "glosses")}

PACKS = [
    ("English Wiktionary", "en", "tr", [term("run", [RUN], rules="v")]),
    ("TDK", "tr", "en", [term("kitap", ["Ciltli veya ciltsiz sayfalar."], rules="n"),
                        term("koşmak", ["race"]), term("yarışmak", ["race"])]),
    ("Turkish Wiktionary", "tr", "en", [term("kitap", ["book"]), term("yazmak", [
        "to write", {"type": "structured-content", "content": node("details", [
            node("summary", "Usage"), "Bir mektup yazmak."])}, *[f"Sense {n}." for n in range(3, 41)]
    ], rules="v")]),
    ("Japanese", "ja", "en", [term("日本", ["Japan"], "にほん")]),
    ("Arabic", "ar", "en", [term("كتاب", ["book (English)", "هذا كتاب. Example."], "كِتَاب")]),
]


def create_library(directory):
    with TemporaryDirectory() as tmp:
        for title, source, target, entries in PACKS:
            path = Path(tmp) / "pack.zip"
            files = {"index.json": {"title": title, "format": 3, "revision": "fixture-1",
                                    "sourceLanguage": source, "targetLanguage": target},
                     "term_bank_1.json": entries}
            if source == "ja":
                files["term_meta_bank_1.json"] = [
                    ["日本", "pitch", {"reading": "にほん", "pitches": [{"position": 2}]}]]
            with ZipFile(path, "w") as archive:
                for name, value in files.items():
                    archive.writestr(ZipInfo(name), json.dumps(value, ensure_ascii=False).encode())
            import_yomitan(path, directory)
