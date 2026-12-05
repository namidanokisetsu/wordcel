"""Text shortcuts also accept injected keys from accessibility input tools."""
import sys
import threading

from pynput.keyboard import GlobalHotKeys, HotKey, Key, KeyCode
from wordcel.gui.keyboard_listener import MacListenerMixin


MODIFIER_VKS = {Key.ctrl: (0x11,), Key.shift: (0x10,), Key.alt: (0x12,), Key.cmd: (0x5B, 0x5C)}


class TextHotKeys(MacListenerMixin, GlobalHotKeys):
    def __init__(self, bindings):
        self._bindings_lock = threading.RLock()
        self._swallowed = set()
        super().__init__(bindings)
        self.update_bindings(bindings)

    def update_bindings(self, bindings):
        hotkeys = [(frozenset(HotKey.parse(binding)), callback) for binding, callback in bindings.items()]
        chords = []
        if sys.platform == "win32":
            import ctypes
            self._key_state = ctypes.windll.user32.GetAsyncKeyState
            for keys, _ in hotkeys:
                required = keys & MODIFIER_VKS.keys()
                for key in keys - required:
                    native = getattr(key, "value", key)
                    vk = native.vk or (ord(native.char.upper()) if native.char and len(native.char) == 1 else None)
                    if vk:
                        chords.append((vk, required))
        with self._bindings_lock:
            if bindings == getattr(self, "_bindings", None):
                return
            self._bindings = dict(bindings)
            self._hotkeys = hotkeys
            self._native_chords = chords
            self._held = set()

    def _convert(self, code, msg, data):
        with self._bindings_lock:
            return self._convert_locked(code, msg, data)

    def _convert_locked(self, code, msg, data):
        converted = super()._convert(code, msg, data)
        if converted is not None:
            message, vk = converted
            down = msg in self._PRESS_MESSAGES
            if down:
                matches = [required for key, required in self._native_chords if key == vk]
                if matches:
                    held = {key for key, group in MODIFIER_VKS.items()
                            if any(self._key_state(modifier) & 0x8000 for modifier in group)}
                    if held in matches:
                        self._swallowed.add(vk)
            if vk in self._swallowed:
                if not down:
                    self._swallowed.discard(vk)
                # Dispatch our shortcut, but keep it out of the source application's text field.
                self._message_loop.post(self._WM_PROCESS, message, vk)
                self.suppress_event()
        return converted

    def canonical(self, key):
        canonical = super().canonical(key)
        vk = getattr(key, "vk", None)
        if sys.platform == "win32" and vk is not None and 0x41 <= vk <= 0x5A:
            return KeyCode.from_char(chr(vk).lower())
        return canonical

    def _on_press(self, key, injected=False):
        with self._bindings_lock:
            key = self.canonical(key)
            if key in self._held:
                return
            self._held.add(key)
            modifiers = self._held & MODIFIER_VKS.keys()
            for keys, callback in self._hotkeys:
                if (key in keys and keys <= self._held and keys & MODIFIER_VKS.keys() == modifiers
                        and (key not in MODIFIER_VKS or keys == modifiers)):
                    callback()

    def _on_release(self, key, injected=False):
        with self._bindings_lock:
            self._held.discard(self.canonical(key))


def validate_shortcuts(values):
    """Blank disables a binding; compare parsed keys to catch reordered duplicates."""
    from pynput.keyboard import HotKey
    seen = []
    for value in values:
        if not value:
            continue
        keys = frozenset(HotKey.parse(value))
        if not keys or keys in seen:
            raise ValueError("Shortcuts must be nonempty and distinct.")
        seen.append(keys)
