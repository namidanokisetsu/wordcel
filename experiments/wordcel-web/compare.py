"""Windows WebView2/Qt comparison. Test-only dependencies: psutil, websocket-client."""
import argparse
import ast
import base64
from contextlib import contextmanager
import json
import os
from pathlib import Path
import platform
import re
import statistics
import subprocess
import sys
from tempfile import TemporaryDirectory
import time
from urllib.request import build_opener, ProxyHandler

import psutil
import websocket
from PIL import Image, ImageChops

from fixtures import create_library
from parity.reference import REFERENCE

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parents[1]
WORDS = ("kitap", "run", "race")
LOCAL = build_opener(ProxyHandler({}))


def until(check, process, timeout=15):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        if process.poll() is not None:
            raise RuntimeError(f"Child exited with {process.returncode}")
        time.sleep(.01)
    raise TimeoutError(check)


def private_mib(pid):
    root = psutil.Process(pid)
    # Private commit avoids double-counting shared DLLs across browser processes.
    return sum(p.memory_info().private for p in (root, *root.children(recursive=True)) if p.is_running()) / 2**20


@contextmanager
def child(command, env, log):
    with log.open("w", encoding="utf-8") as stderr:
        proc = subprocess.Popen(command, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=stderr, encoding="utf-8")
        try:
            yield proc
            try:
                descendants = psutil.Process(proc.pid).children(recursive=True)
            except psutil.NoSuchProcess:
                descendants = []
            proc.wait(timeout=10)
            psutil.wait_procs(descendants, timeout=5)
            if proc.returncode:
                raise RuntimeError(f"Child exited with {proc.returncode}. See {log}")
        finally:
            if proc.poll() is None:
                for p in reversed(psutil.Process(proc.pid).children(recursive=True)):
                    try:
                        p.kill()
                    except psutil.NoSuchProcess:
                        pass
                proc.kill()
                proc.wait()
            proc.stdin.close()
            proc.stdout.close()


class Page:
    def __init__(self, directory, process, port=None):
        diagnostic = "No WebView2 target"
        def endpoint():
            nonlocal diagnostic
            try:
                active = port or int(next(directory.rglob("DevToolsActivePort")).read_text().splitlines()[0])
                with LOCAL.open(f"http://127.0.0.1:{active}/json/list", timeout=1) as response:
                    targets = json.load(response)
                    diagnostic = [(p.get("type"),p.get("url","").split(":")[0],"webSocketDebuggerUrl" in p) for p in targets]
                    return next((p.get("webSocketDebuggerUrl") for p in targets
                                 if p.get("url") in ("http://wordcel.localhost/","wordcel://localhost/")), None)
            except (OSError, StopIteration, ValueError, IndexError) as error:
                diagnostic = repr(error)
                return None
        try:
            url = until(endpoint, process)
        except TimeoutError as error:
            raise TimeoutError(f"WebView2 inspection failed: {diagnostic}") from error
        self.socket = websocket.create_connection(url, suppress_origin=True, timeout=8,
                                                  http_no_proxy=["127.0.0.1", "localhost"])
        self.serial = 0
        self.process = process

    def close_window(self):
        # The WebView can close before acknowledging Escape. child() verifies the process exit.
        self.socket.send(json.dumps(dict(id=self.serial + 1, method="Input.dispatchKeyEvent",
            params=dict(type="keyDown", key="Escape", code="Escape", windowsVirtualKeyCode=27))))

    def call(self, method, **params):
        self.serial += 1
        self.socket.send(json.dumps(dict(id=self.serial, method=method, params=params)))
        while True:
            message = json.loads(self.socket.recv())
            if message.get("id") == self.serial:
                if "error" in message:
                    raise RuntimeError(message["error"])
                return message["result"]

    def js(self, expression):
        response = self.call("Runtime.evaluate", expression=expression, returnByValue=True, awaitPromise=True)
        if "exceptionDetails" in response:
            raise RuntimeError(response["exceptionDetails"])
        return response["result"].get("value")

    def switch(self, language):
        if self.js("activeProfile") != language:
            self.js(f"window.switchProfile({json.dumps(language)})")
            until(lambda: self.js(f"activeProfile==={json.dumps(language)} && !inFlight"), self.process)

    def search(self, word, language="tr", submit_only=False):
        self.switch(language)
        self.js("query.focus();query.select()")
        if submit_only:
            self.js(f"query.value={json.dumps(word)}")
        else:
            self.call("Input.insertText", text=word)
        for key in ("keyDown", "keyUp"):
            self.call("Input.dispatchKeyEvent", type=key, key="Enter", code="Enter", windowsVirtualKeyCode=13,
                      **({"text": "\r"} if key == "keyDown" else {}))
        return self.js("revision")


def check_layouts(page, proc, output):
    page.js("""element('layouts').click(); element('duplicate').click();
        element('preset-name').value='Reading';
        element('html-code').value='<slot name="headword"></slot>';
        element('apply-layout').click()""")
    assert page.js("element('editor').open && element('layout-error').textContent.includes('slots')")
    page.js("""element('html-code').value='<div class="top"><slot name="dictionaries"></slot></div><slot name="headword"></slot>';
        const source = element('style-source');
        source.value='TDK'; source.dispatchEvent(new Event('change'));
        element('labels-rule').value='hide'; element('examples-rule').value='hide';
        element('css-code').value=':scope { background-color: rgb(31, 47, 63) }';
        element('preview-layout').click()""")
    assert page.js("!!element('sample').querySelector('.top .dictionary') && !current.article.querySelector('.top')")
    page.js("element('apply-layout').click()")
    until(lambda: page.js("!element('editor').open && current.layout==='Reading'"), proc)
    assert page.js("""Array.from(current.article.querySelectorAll('.dictionary')).every(d =>
        (getComputedStyle(d).backgroundColor === 'rgb(31, 47, 63)') === (d.dataset.dictionary === 'TDK'))""")
    assert page.js("""Array.from(current.article.querySelectorAll('.dictionary')).every(d => {
        const example=d.querySelector('.example'), label=d.querySelector('.part-of-speech,.grammar-label');
        return example && label && [example,label].every(node => (getComputedStyle(node).display === 'none') ===
            (d.dataset.dictionary === 'TDK'));
    })""")
    png = page.call("Page.captureScreenshot", format="png")
    (output / "web-custom-kitap.png").write_bytes(base64.b64decode(png["data"]))
    page.js("current.article.querySelector('summary').focus()")
    for kind in ("keyDown", "keyUp"):
        page.call("Input.dispatchKeyEvent", type=kind, key="Enter", code="Enter", windowsVirtualKeyCode=13,
                  **({"text": "\r"} if kind == "keyDown" else {}))
    assert page.js("!current.article.querySelector('details').open")
    page.call("Emulation.setDeviceMetricsOverride", width=250, height=320, deviceScaleFactor=1.5, mobile=False)
    try:
        assert page.js("current.article.clientWidth >= current.article.scrollWidth && document.body.scrollWidth <= innerWidth")
        page.js("current.article.querySelector('summary').click()")
        assert page.js("current.article.innerText.includes('Ciltli')")
    finally:
        page.call("Emulation.clearDeviceMetricsOverride")


def inspect_popup(page, proc, output):
    cases = {}

    def capture(case):
        page.js("document.fonts.ready.then(() => new Promise(requestAnimationFrame))")
        cases[case] = page.js("""(() => {
            const heading = current.article.querySelector("h2") || current.article;
            const range = document.createRange();
            range.selectNodeContents(heading);
            const box = range.getBoundingClientRect();
            return {client:[innerWidth, innerHeight], heading:[box.x,box.y], text:current.article.innerText,
                entries:current.data.entries, span:current.data.span, source:current.data.source,
                target:current.data.target, dpr:devicePixelRatio, font:getComputedStyle(heading).fontFamily}
        })()""")
        cases[case]["entries"] = [{k: entry[k] for k in ("id", "source", "term", "reading")}
                                  for entry in cases[case]["entries"]]
        png = page.call("Page.captureScreenshot", format="png")
        (output / f"web-{case}.png").write_bytes(base64.b64decode(png["data"]))

    for word in (*WORDS, "yazmak", "zzzzzz", "كِتَاب"):
        revision = page.search(word, "ar" if word == "كِتَاب" else "tr")
        until(lambda: page.js(f"current?.data.id === {revision}"), proc)
        capture("arabic" if word == "كِتَاب" else word)
        if word == "kitap":
            assert page.js("current.article.querySelectorAll('.dictionary > details').length === 2")
            page.js("current.article.querySelector('summary').click()")
            assert page.js("!current.article.innerText.includes('Ciltli') && current.article.innerText.includes('book')")
        if word == "run":
            assert "We run every morning." in cases[word]["text"]
            assert page.js("getComputedStyle(current.article.querySelector('.example')).display === 'block'")
        if word == "yazmak":
            assert page.js("current.article.innerText.includes('Sense 40.')")
            assert page.js("""(() => {
                const rows = current.article.querySelectorAll('.definitions > li > .meaning');
                return rows.length === 40 && rows[0].offsetLeft === rows[9].offsetLeft &&
                    rows[1].offsetHeight <= rows[0].offsetHeight;
            })()""")
            page.js("current.article.querySelector('details details summary').click()")
            assert page.js("current.article.innerText.includes('Bir mektup yazmak.')")
            page.js("""current.article.scrollTop = current.article.scrollHeight;
                const range = document.createRange();
                range.selectNodeContents(current.article.querySelector('h2'));
                getSelection().removeAllRanges(); getSelection().addRange(range);
                current.article.dispatchEvent(new MouseEvent('mouseup',{bubbles:true}))""")
            assert page.js("!history.length && !pending")
            page.js("""current.data.selectionLookup=true;
                current.article.dispatchEvent(new MouseEvent('mouseup',{bubbles:true}))""")
            until(lambda: page.js("history.length === 1"), proc)
            page.js("shortcuts.back = ''")
            page.js("document.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowLeft',code:'ArrowLeft',altKey:true}))")
            assert page.js("history.length === 1")
            page.js("""shortcuts.back='Alt+ArrowLeft';
                document.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowLeft',code:'ArrowLeft',altKey:true}))""")
            assert page.js("current.article.scrollTop > 0 && getSelection().toString()==='yazmak'")
        if word == "كِتَاب":
            assert page.js("current.layout !== 'Reading' && !current.article.querySelector('.top')")
            assert page.js("getComputedStyle(current.article.querySelector('h2')).direction === 'rtl'")
            assert page.js("Array.from(current.article.querySelectorAll('ol > li'), li => getComputedStyle(li).direction)") == ["ltr", "rtl"]
            assert page.js("current.article.scrollWidth === current.article.clientWidth")
    page.switch("ja")
    page.js("lookup('前日本へ', {preview:true, offset:1, profile:'ja', vertical:true})")
    until(lambda: page.js("current?.preview"), proc)
    until(lambda: page.js("innerHeight === 72"), proc)
    capture("hover")
    assert cases["hover"]["span"] == [1, 3]
    assert page.js("current.article.querySelector('ruby rt').textContent === 'にほん'")
    page.js("togglePin(); lookup('犬', {preview:true, profile:'ja'})")
    assert page.js("current.data.context === '前日本へ' && pinned && !current.preview")
    until(lambda: page.js("""(() => {
        const chrome = document.body.getBoundingClientRect().height - pages.getBoundingClientRect().height;
        const height = Math.ceil(current.article.firstElementChild.getBoundingClientRect().height + chrome);
        return Math.abs(innerHeight - Math.min(340, Math.max(190, height))) <= 1;
    })()"""), proc)
    capture("pinned")
    page.js("""togglePin(); lookup('犬', {profile:'ja'});
        query.dispatchEvent(new CompositionEvent('compositionstart'))""")
    assert page.js("composing && pending === null && current.data.context === '前日本へ'"), page.js("[composing,pending,current.data.context]")
    page.js("openSearch()")
    page.switch("tr")
    page.js("""query.value='run';
        query.dispatchEvent(new CompositionEvent('compositionend'));
        query.value='ki'; query.dispatchEvent(new Event('input'));
        query.value='kitap'; query.dispatchEvent(new Event('input'))""")
    until(lambda: page.js("current?.data.text === 'kitap' && inFlight === null"), proc)
    page.js("query.value='';query.dispatchEvent(new Event('input'))")
    assert page.js("current === null && !pages.childElementCount")
    assert page.js("""(() => {
        const nodes = content('<p title="x" onclick="x()">literal &lt;tag&gt;</p><img src="absent"><iframe></iframe>');
        return !nodes.querySelector('img,iframe,[onclick]') && nodes.textContent==='literal <tag>';
    })()""")
    page.search("kitap")
    until(lambda: page.js("current?.data.text==='kitap'"), proc)
    check_layouts(page, proc, output)
    page.search("كِتَاب", "ar")
    until(lambda: page.js("current?.profile==='ar'"), proc)
    assert page.js("!current.article.querySelector('.top')")
    page.search("resim")
    until(lambda: page.js("current?.data.text==='resim' && current.article.querySelector('img')?.naturalWidth===48"), proc)
    return cases


def compare_cases(output, results):
    pairs = {}
    for case, qt in results["qt"][0]["cases"].items():
        web = results["web"][0]["cases"][case]
        assert (web["entries"], web["source"], web["target"]) == (qt["entries"], qt["source"], qt["target"]), case
        delta = [round(w-q, 2) for w, q in zip(web["heading"], qt["heading"])]
        pair = dict(qt=qt["client"], web=web["client"], heading_delta=delta)
        with Image.open(output / f"qt-{case}.png") as a, Image.open(output / f"web-{case}.png") as b:
            if a.size == b.size:
                diff = ImageChops.difference(a.convert("RGB"), b.convert("RGB"))
                diff.save(output / f"diff-{case}.png")
                pair["different_pixels"] = sum(diff.convert("L", (1, 1, 1, 0)).histogram()[1:])
        pairs[case] = pair
    results["visual"] = pairs


def reference_inventory(reference):
    # Classify conservatively. A shared engine passing a Qt test does not prove a native host workflow.
    cases = {}
    for path in sorted((reference / "tests").glob("test_*.py")):
        for cls in ast.parse(path.read_text(encoding="utf-8-sig")).body:
            if isinstance(cls, ast.ClassDef):
                for method in cls.body:
                    if isinstance(method, ast.FunctionDef) and method.name.startswith("test_"):
                        calls = {node.func.id for node in ast.walk(method)
                                 if isinstance(node, ast.Call) and isinstance(node.func, ast.Name)}
                        placement = path.stem == "test_popup_placement" and calls & {"lookup_geometry", "expanded_geometry"}
                        cases[f"{path.stem}.{cls.name}.{method.name}"] = (
                            "Rust placement differential: parity/check_placement.py" if placement else "Open for standalone Rust"
                        )
    return cases


def run_web(env, library, output, index, rounds, standalone):
    log = output / f"web-{index}.log"
    directory = library.parent / "standalone"
    directory.mkdir(exist_ok=True)
    if not index:
        (directory / "settings.json").write_text(json.dumps({
            "profiles":{language:{"display":{"headwordFurigana": language == "ja",
                "pinnedGrammar":language == "tr", "snapScrolling":False, "copyButton":False}}
                for language in ("tr","ja","ar")},
            "audio":{language:{"playback":{"autoplay":"off"}} for language in ("tr","ja","ar")}
        }))
    command = [standalone, "--library", library, "--profile", "tr", "--data-dir", directory, "--exit-on-close"]
    start = time.time()
    with child(command, dict(env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=0"), log) as proc:
        def trace():
            return log.read_text(encoding="utf-8", errors="replace")
        ready = until(lambda: re.search(r"t=([\d.]+) id=0 web_paint", trace()), proc)
        result = dict(ready_ms=(float(ready[1]) - start) * 1000, private_mib=private_mib(proc.pid), samples=[])
        page = Page(directory, proc)
        try:
            assert page.js("document.activeElement===query")
            if index == 1:
                # Check that the selected preset survives a fresh process, then measure the stock view.
                page.search("kitap")
                until(lambda: page.js("current?.layout==='Reading' && !!current.article.querySelector('.top')"), proc)
                page.js("""element('layouts').click();element('reset-layout').click();
                    element('apply-layout').click()""")
                until(lambda: page.js("!element('editor').open && !current.article.querySelector('.top')"), proc)
                page.js("""element('layouts').click();element('preset').value='';
                    element('preset').dispatchEvent(new Event('change'));element('apply-layout').click()""")
                until(lambda: page.js("!element('editor').open && current.layout===''"), proc)
            for cycle in range(rounds + 1):
                for word in WORDS:
                    revision = page.search(word, submit_only=True)
                    pattern = rf"id={revision} web_paint elapsed_ms=([\d.]+)"
                    event = until(lambda: re.search(pattern, trace()), proc)
                    assert page.js(f"current.data.text === {json.dumps(word)}"), (word, revision, page.js("[current.data.text, query.value, language.value, inFlight, pending, document.activeElement.id]"))
                    if cycle:
                        result["samples"].append([word, float(event[1])])
            if index == 0:
                result["cases"] = inspect_popup(page, proc, output)
                from parity.native_placement import check_native_placement
                page.switch("ja")
                check_native_placement(page, proc)
            page.close_window()
        finally:
            page.socket.close()
    return result


def run_qt(env, library, output, index, rounds, reference):
    command = [sys.executable, ROOT / "qt_reference.py", library, output, "--rounds", str(rounds), "--wait"]
    if index == 0:
        command.append("--screens")
    start = time.perf_counter()
    with child(command, dict(env, PYTHONPATH=os.pathsep.join([str(reference / "src"), env.get("PYTHONPATH", "")])),
               output / f"qt-{index}.log") as proc:
        ready = json.loads(proc.stdout.readline())["ready"]
        memory = private_mib(proc.pid)
        proc.stdin.write("\n")
        proc.stdin.flush()
        result = json.loads(proc.stdout.readline())
    return dict(result, ready_ms=(ready - start) * 1000, private_mib=memory)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--standalone", required=True, type=Path, help="Packaged Rust executable")
    parser.add_argument("--launches", default=10, type=int)
    parser.add_argument("--rounds", default=5, type=int)
    args = parser.parse_args()
    reference = args.reference.resolve()
    sha = subprocess.check_output(["git", "-C", reference, "rev-parse", "HEAD"], text=True).strip()
    if sha != REFERENCE or subprocess.check_output(["git", "-C", reference, "status", "--porcelain", "--", "src"]):
        parser.error("Use a clean checkout of the pinned reference.")
    sys.path.insert(0, str(reference / "src"))
    args.standalone = args.standalone.resolve(strict=True)
    if args.launches < 1 or args.rounds < 1:
        parser.error("Use at least one launch and round.")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, WORDCEL_TIMING="1", PYTHONIOENCODING="utf-8", QT_QPA_PLATFORM="windows")
    results = dict(reference=sha, candidate=subprocess.check_output(["git", "-C", REPO, "rev-parse", "HEAD"],
                                                                     text=True).strip(),
                   os=platform.platform(), executable=str(args.standalone), qt=[], web=[])
    with TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        library = Path(tmp) / "dictionaries"
        create_library(library)
        for index in range(args.launches):
            for name in (("qt", "web") if index % 2 == 0 else ("web", "qt")):
                run = (run_qt(env, library, output, index, args.rounds, reference) if name == "qt"
                       else run_web(env, library, output, index, args.rounds, args.standalone))
                results[name].append(run)
                (output / "samples.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    compare_cases(output, results)
    (output / "samples.json").write_text(json.dumps(results, indent=2), encoding="utf-8")
    (output / "reference-inventory.json").write_text(json.dumps(dict(reference=sha,
        tests=reference_inventory(reference)), indent=2), encoding="utf-8")
    for name in ("qt", "web"):
        runs = results[name]
        print(name, "cold median ms", round(statistics.median(r["ready_ms"] for r in runs)),
              "private MiB", round(statistics.median(r["private_mib"] for r in runs)))
        for word in WORDS:
            times = sorted(t for run in runs for w, t in run["samples"] if w == word)
            print(word, "median/p95 ms", round(statistics.median(times), 1), round(times[(95 * len(times)-1)//100], 1))


if __name__ == "__main__":
    main()
