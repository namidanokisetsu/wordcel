"""Time packaged WebView save clicks against a delayed, disposable AnkiConnect endpoint."""
from contextlib import closing
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import argparse
import base64
import io
from PIL import Image
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import statistics
from tempfile import TemporaryDirectory
from threading import Event, Thread
import time

from fixtures import create_library
from parity.reference import HERE as ROOT


def reference_saves(library, settings, submitted):
    from PyQt6.QtWidgets import QApplication
    from wordcel.anki import AnkiSettings
    from wordcel.dictionary.library import Library
    from wordcel.gui.anki import export_note

    application = QApplication.instance() or QApplication(["fixture", "-platform", "offscreen"])
    options = AnkiSettings(enabled=True, deck=settings["deck"], model=settings["model"], tags=(),
                           fields=settings["fields"], endpoint=settings["endpoint"], api_key=settings["key"])
    samples = []
    with closing(Library(library)) as db:
        for note in submitted:
            word = note["fields"]["Front"]
            entries = db.lookup(word, "tr" if word != "run" else "en")
            start = time.perf_counter()
            export_note(entries, word, "", options, encountered=word)
            samples.append((time.perf_counter() - start) * 1000)
    return samples


def exercise(executable, delay, media=False, screenshot=False):
    blocked, release = Event(), Event()
    nonce = secrets.token_hex(16)
    notes, calls, uploads, opened, existing = [], [], [], [], []
    gate, started = Event(), Event()
    gate.set()

    class Service(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert request["key"] == nonce
            action = request["action"]
            calls.append(action)
            if action == "storeMediaFile":
                uploads.append(request["params"])
            if action == "version":
                blocked.set()
                assert release.wait(4), "Discovery blocked saving"
            if action == "multi":
                assert blocked.wait(2)
            if action == "wordcelQueued":
                assert started.wait(2) and len(notes) == 21
                gate.set()
            if action == "guiBrowse":
                opened.append(request["params"]["query"])
                if len(opened) == 1:
                    existing.extend([31,42,31])
                else:
                    existing.clear()
                    gate.clear()
            if action == "addNote":
                if not notes:
                    assert blocked.is_set()
                    release.set()
                if not gate.is_set():
                    started.set()
                    assert gate.wait(4)
                notes.append(request["params"]["note"])
            values = dict(wordcelProbe=nonce, wordcelQueued=True, version=6, deckNames=["Test"], modelNames=["Basic"], modelFieldNames=["Front","Back","Sound","Image"], storeMediaFile='a&b.png' if not media else "stored.wav",
                          deckNamesAndIds={"Test":1}, modelNamesAndIds={"Basic":2}, findNotes=existing, guiBrowse=[], addNote=len(notes))
            if action == "multi":
                result = [dict(result=values[item["action"]], error=None) for item in request["params"]["actions"]]
            else:
                result = values[action]
            time.sleep(delay)
            body = json.dumps(dict(result=result, error=None)).encode()
            self.send_response(200)
            self.send_header("Content-Type","application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    with ThreadingHTTPServer(("127.0.0.1", 0), Service) as server, TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        Thread(target=server.serve_forever, daemon=True).start()
        root = Path(tmp)
        library = root / "library"
        create_library(library)
        settings = dict(enabled=True, deck="Test", model="Basic", fields=dict(Front="expression", Back="glossary"),
                        endpoint=f"http://127.0.0.1:{server.server_port}/", key=nonce)
        profile = "en" if screenshot else "ja" if media else "tr"
        path = root / "settings.json"
        config = {}
        if media:
            from smoke_standalone import recording
            from wordcel.anki import media_value
            wav = recording(root)
            filename = media_value(wav, "wav")["filename"]
            config = json.loads(path.read_text())
            settings["fields"]["Sound"] = "word_audio"
        if screenshot:
            from smoke_standalone import native_ocr_cases
            from wordcel.anki import media_value
            image = next(path for code, _, _, path in native_ocr_cases(root) if code == "en")
            with Image.open(image) as sample:
                frame = Image.effect_noise((1920,1080),50).convert("RGBA")
                frame.paste(sample, (0,0))
                frame.save(image)
            settings["fields"]["Image"] = "picture"
        config["profiles"] = {profile:{"anki":settings}}
        path.write_text(json.dumps(config))
        report = root / "report.json"
        cmd = [executable, "--data-dir", root, "--library", library, "--profile", profile, "--paint-report", report]
        if screenshot:
            cmd.extend(["--ocr-image", image, "60", "70"])
        try:
            subprocess.run(cmd, check=True, timeout=45, env=dict(os.environ, WORDCEL_ANKI_PROBE=nonce))
            result = json.loads(report.read_bytes())
            assert "samples" in result, result
            timings = result["samples"]
            assert calls[0] == "wordcelProbe" and calls.count("version") == 1, calls
            saves = [action for action in calls[1:] if action not in ("version","deckNames","modelNames")]
            if screenshot or media:
                assert len(timings) == len(notes) == 1 and opened == ["nid:1"]
                expected = ["multi","multi","storeMediaFile","multi","addNote","guiBrowse"]
                assert saves == (expected if screenshot else ["multi","multi"] + expected), calls
                if media:
                    assert notes[0]["fields"]["Sound"] == "[sound:stored.wav]"
                if screenshot:
                    assert notes[0]["fields"]["Image"] == '<img src="a&amp;b.png">'
            else:
                assert len(timings) == 21 and opened == ["nid:21", "nid:31,42"]
                assert len(notes) == 24 and started.is_set() and gate.is_set()
                assert [(n["deckName"],n["fields"]["Front"]) for n in notes] == [
                    ("Test",("kitap","run")[i % 2]) for i in range(21)] + [("Test","kitap"),("Test","run"),("Test","resim")]
                asset, = library.glob("*.assets/*.png")
                upload, = uploads
                with Image.open(asset) as expected, Image.open(io.BytesIO(base64.b64decode(upload["data"]))) as actual:
                    assert actual.size == expected.size and actual.convert("RGBA").tobytes() == expected.convert("RGBA").tobytes()
                back = notes[-1]["fields"]["Back"]
                assert 'src="a&amp;b.png"' in back and "wordcel-image:" not in back, back
                sent = notes.copy()
                notes.clear()
                baseline = reference_saves(library, settings, sent)
                original = notes[-1]["fields"]["Back"]
                notes[-1]["fields"]["Back"] = re.sub(r'src="wordcel-image:/[^"]+"', 'src="a&amp;b.png"', original)
                assert notes == sent, (original, back)
                baseline = baseline[:21]
                print(f"Reference export only, first {baseline[0]:.1f} ms, median {statistics.median(baseline[1:]):.1f} ms")
                print("Three queued saves retained the original profile during a blocked request and a Japanese lookup")
        finally:
            release.set()
            gate.set()
            server.shutdown()
        if media or screenshot:
            # Keep the independent hash and pixel comparisons outside the confirmation timing.
            upload, = uploads
            data = base64.b64decode(upload["data"])
            if screenshot:
                assert upload["filename"] == media_value(data, "png")["filename"]
                with Image.open(io.BytesIO(data)) as uploaded:
                    assert uploaded.size == frame.size and uploaded.tobytes() == frame.tobytes()
            else:
                assert upload["filename"] == filename and data == wav
            kind = "1080p OCR screenshot" if screenshot else "Played WAV"
            print(f"{kind} upload, duplicate recheck and save in {timings[0]:.1f} ms")
            return
        print(f"service delay {delay*1000:g} ms per request, first {timings[0]:.1f} ms, "
              f"warm median {statistics.median(timings[1:]):.1f} ms, max {max(timings[1:]):.1f} ms")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--standalone", type=Path, default=ROOT / "target/release/wordcel-web.exe")
    app = parser.parse_args().standalone.resolve(strict=True)
    exercise(app, 0, screenshot=True)
    exercise(app, 0, media=True)
    for delay in (0, .025):
        exercise(app, delay)
