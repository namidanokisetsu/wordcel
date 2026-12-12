"""Exercise the bundled page, lookup round trip and paint marker on a native desktop."""
from contextlib import closing
import json
from pathlib import Path
import queue
import subprocess
from tempfile import TemporaryDirectory
import threading

from PyQt6.QtCore import QSettings
from PyQt6.QtWidgets import QApplication

from fixtures import create_library
from run import HOST
from rust_library import RustLibrary
from trial_engine import PopupLookup
from wordcel.dictionary.search import SearchEngine


def smoke(worker, directory, language, text, expected, hover=False):
    layout = "Reading" if text == "kitap" else ""
    preset = dict(html='<div><slot name="dictionaries"></slot></div><slot name="headword"></slot>', css="",
                  dictionaries={"TDK": dict(css=":scope {color: silver}", hide_examples=True)})
    with subprocess.Popen([HOST, "--bridge", directory], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True, encoding="utf-8") as host:
        messages = queue.Queue()

        def read():
            for line in host.stdout:
                messages.put(json.loads(line))
            messages.put(None)

        reader = threading.Thread(target=read, daemon=True)
        reader.start()
        try:
            while True:
                request = messages.get(timeout=30)
                if request is None:
                    raise RuntimeError("Host closed before painting")
                if request["action"] == "ready":
                    reply = dict(version=1, type="init", languages=[language], language=language, initial=text,
                                 layouts={language: dict(selected=layout, presets={"Reading": preset})},
                                 hover=hover, offset=1 if hover else 0, timing=True)
                elif request["action"] == "lookup":
                    assert (request["text"], request["language"], request["preview"]) == (text, language, hover)
                    reply = worker.lookup(request)
                    assert [e["term"] for e in reply["entries"]] == expected, reply["entries"]
                    if hover:
                        assert reply["span"] == [1, 3]
                elif request["action"] == "painted":
                    if request["id"] > 0:
                        assert request["layout"] == layout, request
                        print(f"{language} lookup painted", flush=True)
                        break
                    continue
                else:
                    raise RuntimeError(request["action"])
                host.stdin.write(json.dumps(reply) + "\n")
                host.stdin.flush()
        finally:
            host.stdin.close()
            try:
                host.wait(timeout=10)
            except subprocess.TimeoutExpired:
                host.kill()
                raise
            reader.join(2)
        if host.returncode:
            raise RuntimeError(f"Native host exited with {host.returncode}")


def main():
    app = QApplication([])
    with TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        root = Path(tmp)
        create_library(root / "packs")
        settings = QSettings(str(root / "settings.ini"), QSettings.Format.IniFormat)
        with closing(SearchEngine(root / "packs", library_factory=RustLibrary)) as engine:
            worker = PopupLookup(engine, settings)
            for language, text, terms in (("tr", "run", ["run"]), ("tr", "kitap", ["kitap", "kitap"]),
                                          ("tr", "ran", ["run"]), ("tr", "kitaplar", ["kitap", "kitap"]),
                                          ("tr", "kosmak", ["koşmak"]),
                                          ("tr", "race", ["koşmak", "yarışmak"]),
                                          ("ja", "前日本へ", ["日本"]), ("ar", "كِتَاب", ["كتاب"])):
                smoke(worker, root / "web", language, text, terms, language == "ja")


if __name__ == "__main__":
    main()
