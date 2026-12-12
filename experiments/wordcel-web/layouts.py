"""Editable presentation presets in the trial's own settings namespace."""
import json
from urllib.parse import quote, unquote

from PyQt6.QtCore import QSettings


class Layouts:
    def __init__(self, path):
        self.settings = QSettings(str(path), QSettings.Format.IniFormat)

    def profile(self, identity):
        self.settings.sync()
        self.settings.beginGroup(quote(identity, safe=""))
        try:
            selected = self.settings.value("selected", "", str)
            self.settings.beginGroup("presets")
            try:
                presets = {}
                for key in self.settings.childKeys():
                    try:
                        value = json.loads(self.settings.value(key, "", str))
                    except ValueError:
                        continue
                    if isinstance(value, dict) and all(isinstance(value.get(k), str) for k in ("html", "css")):
                        presets[unquote(key)] = value
            finally:
                self.settings.endGroup()
            return dict(selected=selected if selected in presets else "", presets=presets)
        finally:
            self.settings.endGroup()

    def select(self, identity, name, layout):
        prefix = quote(identity, safe="") + "/"
        key = prefix + "presets/" + quote(name, safe="")
        if layout is not None:
            if not name.strip():
                raise ValueError("Name the layout.")
            self.settings.setValue(key, json.dumps(layout))
        elif name and not self.settings.contains(key):
            raise ValueError("Layout no longer exists.")
        self.settings.setValue(prefix + "selected", name)
        self.settings.sync()
        if self.settings.status() != QSettings.Status.NoError:
            raise OSError("Could not save layouts.")
        return self.profile(identity)
