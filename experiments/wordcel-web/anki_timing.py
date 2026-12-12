"""Time actual WebView2 save clicks against a delayed, disposable AnkiConnect endpoint."""
from contextlib import closing
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import argparse
import base64
import io
from PIL import Image
import json
import os
from pathlib import Path
import socket
import statistics
from tempfile import TemporaryDirectory
from threading import Event, Thread
import time

from compare import Page, child, create_library, until, ROOT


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
            entries = db.lookup(word, "tr" if word == "kitap" else "en")
            start = time.perf_counter()
            export_note(entries, word, "", options, encountered=word)
            samples.append((time.perf_counter() - start) * 1000)
    return samples


def check_queue(page, proc, gate, started, notes):
    notes.clear()
    gate.clear()
    try:
        for i, word in enumerate(("kitap","run","kitap")):
            page.search(word, submit_only=True)
            until(lambda: page.js(f"current?.data.text === '{word}' && !!current.article.querySelector('.save-note')"), proc)
            page.js("current.article.querySelector('.save-note').click()")
            if not i:
                assert started.wait(2)
        page.js("language.value='ja'; language.dispatchEvent(new Event('change'))")
        until(lambda: page.js("activeProfile === 'ja'"), proc)
        page.search("日本", "ja", submit_only=True)
        until(lambda: page.js("current?.data.text === '日本'"), proc)
        assert not notes and not page.js("!!current.article.querySelector('.save-note')")
    finally:
        gate.set()
    until(lambda: len(notes) == 3, proc)
    assert [(n["deckName"],n["fields"]["Front"]) for n in notes] == [("Test","kitap"),("Test","run"),("Test","kitap")]
    assert page.js("activeProfile === 'ja' && current.data.text === '日本' && !statusText.textContent")
    print("Three queued saves retained the original profile during a blocked request and a Japanese lookup")


def exercise(executable, delay, media=False, screenshot=False):
    blocked, release, finished = Event(), Event(), Event()
    notes, calls, uploads, opened, existing = [], [], [], [], []
    gate, started = Event(), Event()
    gate.set()

    class Service(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert request["key"] == "fixture"
            action = request["action"]
            calls.append(action)
            if action == "storeMediaFile":
                uploads.append(request["params"])
            if action == "version":
                blocked.set()
                release.wait(4)
                finished.set()
            if action == "guiBrowse":
                opened.append(request["params"]["query"])
            if action == "addNote":
                if not gate.is_set():
                    started.set()
                    assert gate.wait(4)
                notes.append(request["params"]["note"])
            values = dict(version=6, deckNames=["Test"], modelNames=["Basic"], modelFieldNames=["Front","Back","Sound","Image"], storeMediaFile='a&b.png' if screenshot else "stored.wav",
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
                        endpoint=f"http://127.0.0.1:{server.server_port}/", key="fixture")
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
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            port = reservation.getsockname()[1]
        env = dict(os.environ, WORDCEL_TIMING="1",
                   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=f"--remote-debugging-address=127.0.0.1 --remote-debugging-port={port}")
        cmd = [executable, "--data-dir", root, "--library", library, "--profile", profile, "--exit-on-close"]
        if screenshot:
            cmd.extend(["--ocr-image", image, "60", "70"])
        timings = []
        with child(cmd, env, root / "log") as proc:
            until(lambda: "web_paint" in (root / "log").read_text(encoding="utf-8", errors="replace"), proc)
            try:
                page = Page(root, proc, port)
            except TimeoutError:
                print((root / "log").read_text(encoding="utf-8", errors="replace")[-1200:])
                server.shutdown()
                raise
            try:
                for i in range(1 if media or screenshot else 21):
                    word = "run" if screenshot else "日本" if media else ("kitap","run")[i % 2]
                    if not screenshot:
                        page.search(word, profile, submit_only=True)
                    until(lambda: page.js(f"current?.data.text === '{word}' && !!current.article.querySelector('.save-note')"), proc)
                    if media:
                        assert page.js("recordings.exercise(current.article.querySelector('.play-clip'))")["ended"]
                    if i == 0:
                        page.js("element('anki-options').click(); element('anki-refresh').click(); element('anki-close').click()")
                        assert blocked.wait(2)
                    elapsed = page.js("""new Promise((resolve,reject) => {
                        const button = current.article.querySelector('.save-note');
                        const observer = new MutationObserver(() => {
                            observer.disconnect();
                            if (button.textContent !== '✓') reject(button.title);
                            else resolve(performance.now()-start);
                        });
                        observer.observe(button,{childList:true});
                        const start = performance.now();
                        button.click();
                    })""")
                    if not i:
                        assert not finished.is_set()
                        release.set()
                    assert len(notes) == i+1 and notes[-1]["fields"]["Front"] == word
                    if media:
                        assert notes[-1]["fields"]["Sound"] == "[sound:stored.wav]"
                    if screenshot:
                        assert notes[-1]["fields"]["Image"] == '<img src="a&amp;b.png">'
                    if screenshot or media:
                        assert calls[1:] == ["multi","multi","storeMediaFile","multi","addNote"], calls
                    timings.append(elapsed)
                button = "current.article.querySelector('.save-note')"
                page.js(f"{button}.click()")
                until(lambda: page.js(f"!{button}.disabled"), proc)
                assert opened == [f"nid:{len(notes)}"]
                if not media and not screenshot:
                    existing.extend([31,42,31])
                    page.search("run", profile, submit_only=True)
                    until(lambda: page.js("current?.data.text === 'run'"), proc)
                    page.js(f"{button}.click()")
                    until(lambda: page.js(f"!{button}.disabled"), proc)
                    assert page.js(f"{button}.textContent") == "↗"
                    page.js(f"{button}.click()")
                    until(lambda: page.js(f"!{button}.disabled"), proc)
                    assert opened[-1] == "nid:31,42"
                assert len(notes) == len(timings)
                if not media and not screenshot:
                    existing.clear()
                    sent = notes.copy()
                    notes.clear()
                    baseline = reference_saves(library, settings, sent)
                    for left, right in zip(notes, sent, strict=True):
                        assert left == right, (left,right)
                    print(f"Reference export only, first {baseline[0]:.1f} ms, median {statistics.median(baseline[1:]):.1f} ms")
                    if not delay:
                        check_queue(page, proc, gate, started, notes)
                page.call("Input.dispatchKeyEvent", type="keyDown", key="Escape", code="Escape", windowsVirtualKeyCode=27)
            finally:
                release.set()
                page.socket.close()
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
