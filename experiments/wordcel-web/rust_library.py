"""Use the native pack reader for compared Search paths in the web trial."""
import json
import logging
import os
from pathlib import Path
import subprocess

from wordcel.dictionary.library import Library


READER = Path(__file__).resolve().parent / "target" / "release" / (
    "wordcel-lookup.exe" if os.name == "nt" else "wordcel-lookup")


class RustLibrary(Library):
    reader = None

    def refresh(self):
        super().refresh()  # Closes both readers before rescanning the inventory.
        self.native_packs = [(path, meta) for path, meta, _ in self.packs
                             if meta["enabled"] and meta["language"] in {"en", "tr"}]
        self.pack_indices = {path: i for i, (path, _) in enumerate(self.native_packs)}
        if self.native_packs:
            try:
                self.reader = subprocess.Popen([READER], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                               text=True, encoding="utf-8")
                self._request([str(path.resolve()) for path, _ in self.native_packs])
            except (OSError, ValueError) as error:
                self._fallback(error)

    def _request(self, data):
        self.reader.stdin.write(json.dumps(data) + "\n")
        self.reader.stdin.flush()
        return json.loads(self.reader.stdout.readline())

    def _close_reader(self):
        if self.reader is not None:
            try:
                self.reader.stdin.close()
            except BrokenPipeError:
                pass
            self.reader.stdout.close()
            self.reader.wait()
            self.reader = None

    def _fallback(self, error):
        self._close_reader()
        logging.getLogger(__name__).warning("Using Python dictionary reader: %s", error)

    def close(self):
        self._close_reader()
        super().close()

    def _lookup_keys(self, packs, keys, limit, fold=False, inflections=None):
        if (self.reader is not None and packs and not fold and len(keys) == 1
                and next(iter(keys.values())) == "exact" and packs[0][0] in self.pack_indices):
            try:
                rows = self._request(dict(key=next(iter(keys)), limit=-1 if limit is None else limit,
                                          packs=[self.pack_indices[path] for path, _, _ in packs]))
                return [self._entry(*self.native_packs[row["pack"]], row, "exact") for row in rows]
            except (OSError, ValueError) as error:
                self._fallback(error)
        return super()._lookup_keys(packs, keys, limit, fold, inflections)
