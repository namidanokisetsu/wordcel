"""Exercise a packaged overlay over a disposable, borderless Windows fixture in CI."""
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
import time

from PyQt6.QtCore import Qt
from PyQt6.QtWidgets import QApplication, QLabel

from fixtures import create_library


def fullscreen_video(root, user, wait):
    page = root / "player.html"
    page.write_text("""<!doctype html><title>Wordcel player</title>
    <style>body{margin:0;background:#111}video{width:100vw;height:100vh;object-fit:fill}</style>
    <video autoplay muted playsinline></video><script>
    const video = document.querySelector("video"), canvas = document.createElement("canvas");
    canvas.width = screen.width; canvas.height = screen.height;
    const ctx = canvas.getContext("2d");
    let subtitle = "kitap";
    function paint(time) {
        ctx.fillStyle = "#344050";
        ctx.fillRect(0,0,canvas.width,canvas.height);
        ctx.fillStyle = "#507080";
        ctx.fillRect(time/5 % canvas.width,0,120,canvas.height);
        ctx.fillStyle = "white"; ctx.textAlign = "center"; ctx.textBaseline = "middle";
        ctx.font = "bold 54px Arial";
        ctx.fillText(subtitle,canvas.width/2,canvas.height*0.75);
        requestAnimationFrame(paint);
    }
    requestAnimationFrame(paint);
    video.srcObject = canvas.captureStream(30);
    video.onplaying = () => document.title = "Wordcel playing";
    onkeydown = async e => {
        if (e.key.toLowerCase() === "s" && !e.repeat) {
            subtitle = subtitle === "kitap" ? "yazmak" : "";
            document.title = "Wordcel subtitle " + (subtitle || "empty");
        }
        if (e.key.toLowerCase() === "k") {
            subtitle = "kitap";
            document.title = "Wordcel subtitle kitap";
        }
        if (e.key === "f") {
            await video.requestFullscreen();
            video.requestVideoFrameCallback(() => document.title = "Wordcel fullscreen");
        }
    };
    </script>""", encoding="utf-8")
    chrome = Path(os.environ["ProgramFiles"]) / "Google/Chrome/Application/chrome.exe"
    browser = subprocess.Popen([chrome, "--no-first-run", "--no-default-browser-check",
        "--disable-background-networking", f"--user-data-dir={root / 'browser'}", page.as_uri()])
    def active(title):
        hwnd = user.GetForegroundWindow()
        name = ctypes.create_unicode_buffer(256)
        user.GetWindowTextW(wintypes.HWND(hwnd), name, len(name))
        return hwnd if name.value.startswith(title) else None
    try:
        assert wait(lambda: active("Wordcel playing")), "Chrome video did not start"
        user.keybd_event(0x46, 0, 0, 0)
        user.keybd_event(0x46, 0, 2, 0)
        hwnd = wait(lambda: active("Wordcel fullscreen"))
        assert hwnd, "Video did not enter fullscreen"
        return browser, hwnd
    except BaseException:
        browser.terminate()
        raise


def main(turkish=False, video=False):
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Only run on an isolated GitHub-hosted runner")
    user = ctypes.WinDLL("user32")
    user.GetForegroundWindow.restype = wintypes.HWND
    user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    app = QApplication([])
    screen = app.primaryScreen()
    fixture = QLabel("kitap" if turkish else "run", flags=Qt.WindowType.FramelessWindowHint)
    received = set()
    fixture.keyPressEvent = lambda event: received.add(event.nativeVirtualKey())
    fixture.setStyleSheet("background: white; color: black; font: 64px Arial")
    fixture.setAlignment(Qt.AlignmentFlag.AlignCenter)
    fixture.showFullScreen()
    fixture.activateWindow()
    target = int(fixture.winId())
    cursor = wintypes.POINT()
    if not user.GetCursorPos(ctypes.byref(cursor)):
        print("::warning::No interactive input desktop for borderless check")
        return

    def wait(predicate, seconds=15):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            app.processEvents()
            if value := predicate():
                return value
            time.sleep(.025)
        return None

    focused = lambda: user.GetForegroundWindow() == target
    if not wait(focused, 3):
        print("::warning::No foreground desktop for borderless check")
        return
    rect = wintypes.RECT()
    assert user.GetWindowRect(wintypes.HWND(target), ctypes.byref(rect))
    assert fixture.geometry() == screen.geometry()
    x, y = (rect.left + rect.right) // 2, (rect.top + rect.bottom) // 2
    if not user.SetCursorPos(x, y):
        print("::warning::No cursor access for borderless check")
        return

    def key(vk, down):
        if down:
            assert focused(), "Source lost focus"
        user.keybd_event(vk, 0, 0 if down else 2, 0)

    if turkish:
        exe = Path("build/package/wordcel.exe")
        assert (exe.parent / "resources/paddle/onnxruntime.dll").is_file()
    else:
        exe, = Path("dist/rust-dev").glob("*-windows-x64.exe")
    with TemporaryDirectory(delete=False) as temp:
        root = Path(temp)
        if video:
            browser, target = fullscreen_video(root, user, wait)
            assert user.GetWindowRect(wintypes.HWND(target), ctypes.byref(rect))
            x = (rect.left + rect.right) // 2
            y = rect.top + 3 * (rect.bottom - rect.top) // 4
            assert user.SetCursorPos(x,y)
        create_library(root / "dictionaries")
        settings = {"profiles":{"en":{"automaticSelection":True}},
                    "audio":{"en":{"playback":{"volume":0}}},
                    "scanKeys": {"en": {"hold":"F8", "pin":"F9", "dismiss":"F10", "reserve":True}},
                    "shortcuts": {"en": {"search":"F7", "grab":"F6", "hover":"F5", "copyHover":"F4"}},
                    "history": {"enabled":True, "pinned":True, "hover":True, "delay":0.6}}
        if turkish:
            settings = {"profiles":{"tr":{"paddle":True,"display":{"closeOnCursorLeave":True}}},
                        "audio":{"tr":{"playback":{"volume":0}}},
                        "scanKeys":{"tr":{"hold":"Shift","pin":"F9","dismiss":"F10","reserve":True}},
                        "shortcuts":{"tr":{"search":"Control+Shift+KeyD"}},
                        "history":{"enabled":True,"pinned":True}}
            if video:
                settings["history"].update(hover=True, delay=2)
        (root / "settings.json").write_text(json.dumps(settings))
        log = root / "wordcel.stderr"
        with log.open("wb") as stderr:
            proc = subprocess.Popen([exe.resolve(), "--data-dir", root, "--profile", "tr" if turkish else "en", "--background" if turkish else "--scan"], cwd=root, stderr=stderr)
        windows = []

        @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        def find(hwnd, _):
            pid = wintypes.DWORD()
            handle = wintypes.HWND(hwnd)
            user.GetWindowThreadProcessId(handle, ctypes.byref(pid))
            if pid.value == proc.pid:
                title = ctypes.create_unicode_buffer(256)
                user.GetWindowTextW(handle, title, len(title))
                if title.value.startswith("Wordcel Rust Dev"):
                    windows.append(handle)
            return True

        try:
            def ready():
                assert proc.poll() is None
                user.EnumWindows(find, 0)
                return windows
            hwnd = wait(ready)[0]
            visible = lambda: user.IsWindowVisible(hwnd)
            assert not visible() and focused()

            def preview_state():
                foreground = user.GetForegroundWindow()
                title = ctypes.create_unicode_buffer(256)
                user.GetWindowTextW(wintypes.HWND(foreground), title, len(title))
                point = wintypes.POINT()
                user.GetCursorPos(ctypes.byref(point))
                bounds = wintypes.RECT()
                user.GetWindowRect(hwnd, ctypes.byref(bounds))
                return {"visible": bool(visible()), "sourceFocused": focused(),
                        "popupFocused": foreground == hwnd.value, "foreground": title.value,
                        "cursor": (point.x, point.y),
                        "popup": (bounds.left, bounds.top, bounds.right, bounds.bottom),
                        "process": proc.poll()}

            def history_rows():
                db = root / "history.sqlite3"
                if not db.exists():
                    return None
                try:
                    with sqlite3.connect(db.as_uri() + "?mode=ro", uri=True) as connection:
                        return connection.execute("SELECT form FROM encounters ORDER BY id").fetchall()
                except sqlite3.OperationalError:
                    return None

            def recorded(expected=(("run",),)):
                return history_rows() == list(expected)

            def subtitle_changed(text):
                title = ctypes.create_unicode_buffer(256)
                user.GetWindowTextW(wintypes.HWND(target), title, len(title))
                return title.value.startswith("Wordcel subtitle " + text)
            if turkish:
                def registered():
                    if user.RegisterHotKey(None, 1, 6, 0x44):
                        user.UnregisterHotKey(None, 1)
                        return False
                    return True
                assert wait(registered), "Missing Ctrl+Shift+D"
                visits = (("kitap",), ("yazmak",))
                for attempt in range(2):
                    start = time.perf_counter()
                    key(0xA0, True)
                    try:
                        assert wait(visible) and focused(), "Turkish Shift preview"
                        elapsed = (time.perf_counter() - start) * 1000
                        if video:
                            bounds = wintypes.RECT()
                            assert user.GetWindowRect(hwnd, ctypes.byref(bounds))
                            center = wintypes.POINT((bounds.left+bounds.right)//2, (bounds.top+bounds.bottom)//2)
                            user.WindowFromPoint.restype = user.GetAncestor.restype = wintypes.HWND
                            top = user.WindowFromPoint(center)
                            assert user.GetAncestor(wintypes.HWND(top), 2) == hwnd.value, "Popup behind Chrome"
                        print(f"Turkish Shift to visible preview {attempt+1}: {elapsed:.1f} ms", flush=True)
                        if video and not attempt:
                            assert wait(lambda: recorded(visits[:1])), ("Missing initial subtitle", history_rows(), preview_state())
                            key(0x53, True)
                            key(0x53, False)
                            assert wait(lambda: subtitle_changed("yazmak")), "Video did not change subtitle"
                            assert wait(lambda: recorded(visits)), ("Held Shift kept the old subtitle", history_rows(), preview_state())
                            assert visible() and focused()
                            key(0x53, True)
                            key(0x53, False)
                            assert wait(lambda: subtitle_changed("empty")), "Video did not clear subtitle"
                            assert wait(lambda: not visible()), "Cleared subtitle left a stale preview"
                            key(0x4B, True)
                            key(0x4B, False)
                            assert wait(lambda: subtitle_changed("kitap")), "Video did not restore subtitle"
                            assert wait(visible), "Subtitle did not return"
                        if attempt and not video:
                            key(0x78, True)
                            try:
                                assert wait(lambda: recorded((("kitap",),))), ("Turkish pin did not record kitap", history_rows(), preview_state())
                            finally:
                                key(0x78, False)
                    finally:
                        key(0xA0, False)
                    if attempt and video:
                        time.sleep(.15)
                        assert visible(), "Shift release closed preview immediately"
                        user.SetCursorPos(center.x, center.y)
                        time.sleep(.6)
                        assert visible(), "Preview vanished under cursor"
                        user.mouse_event(2, 0, 0, 0, 0)
                        user.mouse_event(4, 0, 0, 0, 0)
                        assert wait(lambda: recorded((*visits, ("kitap",))), 1), "Click after Shift release did not pin"
                        print("Released Shift, entered preview and pinned with one click", flush=True)
                    if attempt:
                        if video:
                            assert wait(lambda: visible() and user.GetForegroundWindow() == hwnd.value), "Turkish mouse pin did not focus the popup"
                        else:
                            assert focused() and visible(), "Turkish keyboard pin took source focus"
                        user.SetCursorPos(rect.left + 2, rect.top + 2)
                    assert wait(lambda: not visible() and focused()), ("Turkish preview dismissal", preview_state())
                print("Turkish Shift, repeated hold, pin and cursor exit passed", flush=True)
                return
            def reserved():
                if user.RegisterHotKey(None, 1, 0, 0x77):
                    user.UnregisterHotKey(None, 1)
                    return False
                return True
            assert wait(reserved), "Fullscreen function key not reserved"
            key(0x77, True)
            try:
                assert wait(visible), "Missing preview"
                assert focused(), "Preview activated the overlay"
                key(0x78, True)
                key(0x78, False)
                assert wait(recorded), "Missing pointed OCR pin"
            finally:
                key(0x77, False)
            assert visible() and focused(), "Pin took focus"
            key(0x79, True)
            key(0x79, False)
            assert wait(lambda: not visible()) and focused(), "Dismissal failed"
            app.processEvents()
            assert not received.intersection({0x77, 0x78, 0x79}), "Reserved key reached fixture"
            user.CreateWindowExW.restype = wintypes.HWND
            field = wintypes.HWND(user.CreateWindowExW(0, "EDIT", "we ran home", 0x50000000,
                                  0, 0, 200, 30, wintypes.HWND(target), None, None, None))
            assert field.value
            user.SetFocus(field)
            user.SendMessageW(field, 0xB1, 3, 6)  # EM_SETSEL
            user.GetFocus.restype = wintypes.HWND
            assert user.GetFocus() == field.value
            assert user.SendMessageW(field, 0xB0, 0, 0) == (6 << 16) + 3
            sequence = user.GetClipboardSequenceNumber()
            key(0x76, True)
            key(0x76, False)
            assert wait(lambda: visible() and user.GetForegroundWindow() == hwnd.value), "Search shortcut failed"
            assert 0x76 not in received, "Search shortcut reached fixture"
            outer, client = wintypes.RECT(), wintypes.RECT()
            assert user.GetWindowRect(hwnd, ctypes.byref(outer)) and user.GetClientRect(hwnd, ctypes.byref(client))
            assert (outer.right-outer.left, outer.bottom-outer.top) == (client.right,client.bottom), "Search has a native title bar"
            if not wait(lambda: recorded((("run",), ("ran",)))):
                with sqlite3.connect((root / "history.sqlite3").as_uri() + "?mode=ro", uri=True) as db:
                    raise AssertionError(("Search selection", db.execute("SELECT form FROM encounters ORDER BY id").fetchall()))
            assert sequence == user.GetClipboardSequenceNumber(), "Clipboard changed"
            print("Borderless capture, pointed run, preview, pin, dismissal, focus and selected-text Search passed", flush=True)

            def selector():
                handle = wintypes.HWND(user.GetForegroundWindow())
                pid = wintypes.DWORD()
                user.GetWindowThreadProcessId(handle, ctypes.byref(pid))
                title = ctypes.create_unicode_buffer(256)
                user.GetWindowTextW(handle, title, len(title))
                if pid.value == proc.pid and title.value.endswith("Grab text"):
                    return handle

            def grab(code=0x75):
                user.keybd_event(code, 0, 0, 0)
                user.keybd_event(code, 0, 2, 0)
                overlay = wait(selector)
                assert overlay, "Missing frozen region selector"
                assert bool(visible()) == (code == 0x75), "Search changed visibility during Grab text"
                return overlay

            grab()
            user.keybd_event(0x1B, 0, 0, 0)
            user.keybd_event(0x1B, 0, 2, 0)
            assert wait(lambda: not selector()) and visible() and sequence == user.GetClipboardSequenceNumber(), "Grab cancellation failed"
            def drag(overlay):
                bounds = wintypes.RECT()
                assert user.GetWindowRect(overlay, ctypes.byref(bounds))
                assert (bounds.left, bounds.top, bounds.right, bounds.bottom) == (rect.left, rect.top, rect.right, rect.bottom)
                for dx, dy, move, button in [(160, 90, 0, 0x201), (-160, -90, 1, 0x202)]:
                    point = ((y + dy - bounds.top) << 16) | (x + dx - bounds.left)
                    user.SendMessageW(overlay, 0x200, move, point)
                    user.SendMessageW(overlay, button, 1 - move, point)
            drag(grab())
            assert wait(lambda: sequence != user.GetClipboardSequenceNumber()), (
                "Grab did not copy", proc.poll(), bool(selector()), bool(visible()), rect.right, rect.bottom)
            assert visible(), "Search dismissed during Grab"
            assert app.clipboard().text().strip().lower() == "run"
            print("Grab text cancellation, reverse drag, OCR and clipboard passed", flush=True)
            drag(grab(0x74))
            assert wait(lambda: visible() and focused()), ("Hover area did not preview", preview_state())
            saved = json.loads((root / "settings.json").read_bytes())["hoverRegion"]
            assert saved["crop"] == [x - rect.left - 160, y - rect.top - 90, 320, 180], saved
            visits = (("run",), ("ran",), ("run",))
            assert wait(lambda: recorded(visits)), "Initial hover was not recorded"
            fixture.setText("xyzzy")
            fixture.repaint()
            assert wait(lambda: not visible()) and focused(), "Dictionary miss left a popup visible"
            fixture.setText("ran")
            fixture.repaint()
            assert wait(lambda: recorded((*visits, ("ran",)))), "Stationary hover did not refresh"
            sequence = user.GetClipboardSequenceNumber()
            key(0x73, True)
            key(0x73, False)
            assert wait(lambda: sequence != user.GetClipboardSequenceNumber()), (
                "Copy hover area failed", proc.poll(), focused(), visible(), 0x73 in received)
            assert app.clipboard().text().strip().lower() == "ran"
            assert wait(lambda: visible() and focused()), "Updated hover preview missing"
            user.SetCursorPos(x + 240, y)
            assert wait(lambda: not visible()), "Leaving hover area did not hide preview"
            print("Stationary hover refresh, delayed history, copy and pointer exit passed", flush=True)
            key(0x74, True)
            key(0x74, False)
            assert wait(lambda: not reserved()) and not visible(), "Stopping hover opened Search"
            user.SetCursorPos(x,y)
            key(0x77, True)
            try:
                assert wait(visible) and focused(), ("Hold from tray did not preview", preview_state())
            finally:
                user.keybd_event(0x77, 0, 2, 0)
            assert wait(lambda: not visible() and not reserved()) and focused(), "Release did not return to tray"
            print("Hold from tray and release without activation passed", flush=True)
            sequence = user.GetClipboardSequenceNumber()
            user.SetFocus(field)
            assert user.SetWindowTextW(field, "run")
            user.SetCursorPos(rect.left + 2, rect.top + 10)
            user.mouse_event(2, 0, 0, 0, 0)
            try:
                wait(lambda: False, .1)
                user.SetCursorPos(rect.left + 150, rect.top + 10)
                wait(lambda: False, .1)
            finally:
                user.mouse_event(4, 0, 0, 0, 0)
            assert wait(visible) and focused(), "Automatic selection changed focus or did not open"
            assert wait(lambda: recorded((*visits, ("ran",), ("run",)))), "Selection not recorded"
            assert sequence == user.GetClipboardSequenceNumber(), "Automatic lookup changed clipboard"
            print("Passive selection opened without activation or clipboard mutation", flush=True)
            user.SetFocus(wintypes.HWND(target))
            app.clipboard().setText("retained")
            def copy_selected(event):
                if event.nativeVirtualKey() == 0x43 and event.modifiers() & Qt.KeyboardModifier.ControlModifier:
                    app.clipboard().setText("ran")
            fixture.keyPressEvent = copy_selected
            key(0x76, True)
            key(0x76, False)
            assert wait(lambda: recorded((*visits, ("ran",), ("run",), ("ran",)))), "Missing Copy fallback"
            assert app.clipboard().text() == "retained", "Original clipboard was lost"
            print("Search read selection from a Copy-only view and restored the clipboard", flush=True)
        finally:
            failed = sys.exc_info()[0] is not None
            user.SetCursorPos(cursor.x, cursor.y)
            if windows:
                user.PostMessageW(windows[0], 0x10, 0, 0)
            if not wait(lambda: proc.poll() is not None, 4):
                proc.terminate()
            proc.wait(timeout=10)
            if failed:
                print(log.read_text(encoding="utf-8", errors="replace"), flush=True)
            if video:
                user.PostMessageW(wintypes.HWND(target), 0x10, 0, 0)
                if not wait(lambda: browser.poll() is not None, 4):
                    browser.terminate()
            fixture.close()
            shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    main("--turkish" in sys.argv, "--video" in sys.argv)
