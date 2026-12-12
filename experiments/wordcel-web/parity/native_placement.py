"""Compare the live Windows popup frame with the Qt placement oracle at the current display scale."""
import ctypes
from ctypes import wintypes
import json
import time

import psutil
from PyQt6.QtCore import QPoint, QRect, QSize
from wordcel.gui.popup_style import expanded_geometry, lookup_geometry


def replay_anchor(user, hwnd, scale):
    class MonitorInfo(ctypes.Structure):
        _fields_ = [("size", wintypes.DWORD), ("bounds", wintypes.RECT),
                    ("area", wintypes.RECT), ("flags", wintypes.DWORD)]

    user.MonitorFromWindow.restype = wintypes.HANDLE
    monitor = user.MonitorFromWindow(wintypes.HWND(hwnd), 2)
    info = MonitorInfo(ctypes.sizeof(MonitorInfo))
    assert user.GetMonitorInfoW(wintypes.HANDLE(monitor), ctypes.byref(info))
    x, y = info.bounds.left, info.bounds.top
    area = info.area
    left, top = x + round((area.left - x) / scale), y + round((area.top - y) / scale)
    width, height = round((area.right - area.left) / scale), round((area.bottom - area.top) / scale)
    return dict(point=[left + width // 2, top + height // 2], area=[left, top, width, height],
                origin=[x, y], scale=scale, preference="more_room", expand_down=False, source=None)


def check_native_placement(page, proc, standalone=False):
    user32 = ctypes.windll.user32
    pid = proc.pid if standalone else next(p.pid for p in psutil.Process(proc.pid).children(recursive=True) if p.name() == "wordcel-web.exe")
    handles = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def collect(hwnd, _):
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(hwnd):
            title = ctypes.create_unicode_buffer(256)
            user32.GetWindowTextW(hwnd, title, len(title))
            if title.value.startswith("Wordcel"):
                handles.append(hwnd)
        return True

    user32.EnumWindows(collect, 0)
    hwnd, = handles

    def rect(client=False):
        result = wintypes.RECT()
        read = user32.GetClientRect if client else user32.GetWindowRect
        assert read(wintypes.HWND(hwnd), ctypes.byref(result))
        return [result.left, result.top, result.right - result.left, result.bottom - result.top]

    def wait(check, info):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            if check():
                return
            time.sleep(.02)
        raise AssertionError((info, rect(), page.js("[outerWidth, outerHeight, innerWidth, innerHeight, "
                            "current?.fromHover, current?.preview, pinned, statusText.textContent]")))

    def target_height():
        return page.js("""Math.min(current.data.anchor.area[3], 340, Math.max(current.preview ? 72 : 190,
            Math.ceil(current.article.firstElementChild.offsetHeight + document.body.offsetHeight - pages.clientHeight)))""")

    def check_frame(geometry, anchor):
        x, y, w, h = geometry.getRect()
        sx, sy = anchor["origin"]
        scale = anchor["scale"]
        expected = [sx + (x - sx) * scale, sy + (y - sy) * scale, w * scale, h * scale]
        # Both Qt and Win32 round logical dimensions and window decorations independently.
        wait(lambda: all(abs(a - b) <= 2 for a, b in zip(rect(), expected)), expected)

    def test():
        original = rect()
        client = rect(True)
        initial_scale = user32.GetDpiForWindow(wintypes.HWND(hwnd)) / 96
        normal = QSize(round(original[2] / initial_scale), round(original[3] / initial_scale))
        frame_h = round((original[3] - client[3]) / initial_scale)
        if standalone:
            page.js("window.realReceive = window.receive; true")
        for vertical in (False, True):
            if standalone:
                anchor = dict(replay_anchor(user32, hwnd, initial_scale), vertical=vertical)
                page.js(f"""window.receive = data => {{
                    if (data.type === 'result') data.anchor = {json.dumps(anchor)};
                    window.realReceive(data);
                }}; true""")
            page.js(f"window.hover('前日本へ', 1, 'ja', {json.dumps(vertical)})")
            wait(lambda: page.js(f"current?.preview && current.data.anchor?.vertical === {json.dumps(vertical)}"),
                 "waiting for OCR replay")
            page.js("document.fonts.ready")
            anchor = page.js("current.data.anchor")
            point, area = QPoint(*anchor["point"]), QRect(*anchor["area"])
            options = dict(expand_down=anchor["expand_down"],
                           source_bounds=QRect(*anchor["source"]) if anchor["source"] else None)
            compact = lookup_geometry(point, QSize(normal.width(), target_height() + frame_h), normal, area,
                                      anchor["preference"], vertical, **options)
            check_frame(compact, anchor)
            page.js("pin.click()")
            pinned = expanded_geometry(compact, QSize(normal.width(), target_height() + frame_h), area,
                                       point, vertical, **options)
            check_frame(pinned, anchor)
            page.js("lookup('犬', false, 0, 'ja', true)")
            wait(lambda: page.js("current?.data.text === '犬'"), "nested result")
            page.js("back.click()")
            assert page.js("current.data.context === '前日本へ'")
            check_frame(pinned, anchor)
            page.js("pin.click()")
            unpinned = expanded_geometry(pinned, compact.size(), area, point, vertical, **options)
            check_frame(unpinned, anchor)
            page.js("element('open').click()")
            wait(lambda: rect() == original, original)
        if standalone:
            page.js("window.receive = window.realReceive; delete window.realReceive")

    user32.SetThreadDpiAwarenessContext.restype = ctypes.c_void_p
    previous = user32.SetThreadDpiAwarenessContext(ctypes.c_void_p(-4))
    try:
        test()
    finally:
        user32.SetThreadDpiAwarenessContext(ctypes.c_void_p(previous))
