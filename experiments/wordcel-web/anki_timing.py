"""Time actual WebView2 save clicks against a delayed, disposable AnkiConnect endpoint."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import statistics
from tempfile import TemporaryDirectory
from threading import Event, Thread
import time

from compare import Page, child, create_library, until, ROOT


def exercise(executable, delay):
    blocked, release, finished = Event(), Event(), Event()
    notes = []

    class Service(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert request["key"] == "fixture"
            action = request["action"]
            if action == "version":
                blocked.set()
                release.wait(4)
                finished.set()
            if action == "addNote":
                notes.append(request["params"]["note"])
            values = dict(version=6, deckNames=["Test"], modelNames=["Basic"], modelFieldNames=["Front","Back"],
                          deckNamesAndIds={"Test":1}, modelNamesAndIds={"Basic":2}, findNotes=[], addNote=len(notes))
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
        (root / "settings.json").write_text(json.dumps({"profiles":{"tr":{"anki":settings}}}))
        env = dict(os.environ, WORDCEL_TIMING='1', WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=0")
        cmd = [executable, "--data-dir", root, "--library", library, "--profile", "tr", "--exit-on-close"]
        timings = []
        with child(cmd, env, root / "log") as proc:
            until(lambda: "id=0 web_paint" in (root / "log").read_text(encoding="utf-8", errors="replace"), proc)
            page = Page(root, proc)
            try:
                for i in range(21):
                    word = ("kitap","run")[i % 2]
                    page.search(word, submit_only=True)
                    until(lambda: page.js(f"current?.data.text === '{word}' && !!current.article.querySelector('.save-note')"), proc)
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
                    timings.append(elapsed)
                page.call("Input.dispatchKeyEvent", type="keyDown", key="Escape", code="Escape", windowsVirtualKeyCode=27)
            finally:
                release.set()
                page.socket.close()
                server.shutdown()
        print(f"service delay {delay*1000:g} ms per request, first {timings[0]:.1f} ms, "
              f"warm median {statistics.median(timings[1:]):.1f} ms, max {max(timings[1:]):.1f} ms")


if __name__ == "__main__":
    for delay in (0, .025):
        exercise(ROOT / "target/release/wordcel-web.exe", delay)
