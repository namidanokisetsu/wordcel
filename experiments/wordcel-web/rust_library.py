"""Use the native pack reader for compared Search paths in the web trial."""
import json
from dataclasses import replace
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

    def _native_query(self, packs, limit, **query):
        try:
            return self._request(dict(query, limit=-1 if limit is None else limit,
                                      packs=[self.pack_indices[path] for path, _, _ in packs]))
        except (OSError, ValueError) as error:
            self._fallback(error)
            return None

    def _exact_forms(self, packs, keys, language, limit, forms):
        if self.reader is not None and packs and language in {"en", "tr"}:
            term, = keys
            matches = self._native_query(packs, limit, kind="forms", key=term, language=language)
            if matches is not None:
                # Folded Turkish redirects can add a shorter or equally short analysis.
                forms.depths = matches["depths"]
                forms.paths = {key: [tuple(path) for path in paths] for key, paths in matches["paths"].items()}
                inflections = forms.inflections()
                entries = []
                for key, rows in matches["groups"]:
                    route = "exact" if key == term else "form"
                    for row in rows:
                        entry = self._entry(*self.native_packs[row["pack"]], row, route)
                        entries.append(replace(entry, inflection=inflections[key]) if route == "form" else entry)
                return entries
        return super()._exact_forms(packs, keys, language, limit, forms)

    def _reverse_rows(self, packs, query, plain, limit, exact_gloss):
        if self.reader is not None and exact_gloss and packs and packs[0][1]["language"] == "tr":
            rows = self._native_query(packs, limit, kind="exact_gloss", query=query, plain=plain)
            if rows is not None:
                return [self._entry(*self.native_packs[row["pack"]], row, "English gloss") for row in rows]
        return super()._reverse_rows(packs, query, plain, limit, exact_gloss)
