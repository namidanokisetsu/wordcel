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
            except OSError:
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

    def _native_rows(self, packs, route, limit, **query):
        try:
            rows = self._request(dict(query, limit=-1 if limit is None else limit,
                                      packs=[self.pack_indices[path] for path, _, _ in packs]))
            return [self._entry(*self.native_packs[row["pack"]], row, route) for row in rows]
        except (OSError, ValueError) as error:
            self._fallback(error)
            return None

    def _lookup_keys(self, packs, keys, limit, fold=False, inflections=None):
        if (self.reader is not None and packs and not fold and len(keys) == 1
                and next(iter(keys.values())) == "exact" and packs[0][0] in self.pack_indices):
            rows = self._native_rows(packs, "exact", limit, kind="exact", key=next(iter(keys)))
            if rows is not None:
                return rows
        return super()._lookup_keys(packs, keys, limit, fold, inflections)

    def _reverse_rows(self, packs, query, plain, limit, exact_gloss):
        if self.reader is not None and exact_gloss and packs and packs[0][1]["language"] == "tr":
            rows = self._native_rows(packs, "English gloss", limit, kind="exact_gloss", query=query, plain=plain)
            if rows is not None:
                return rows
        return super()._reverse_rows(packs, query, plain, limit, exact_gloss)
