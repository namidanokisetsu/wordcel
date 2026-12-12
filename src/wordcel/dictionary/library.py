"""Immutable, indexed Yomitan packs shared by desktop search and OCR lookup."""
from dataclasses import dataclass, replace
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sqlite3
import tempfile
import threading
from time import monotonic, time_ns
import unicodedata
from functools import lru_cache
from wordcel.utils.timing import mark

_changes = {}
_changes_lock = threading.Lock()


def library_changed(directory):
    identity = os.path.normcase(os.path.abspath(directory))
    with _changes_lock:
        _changes[identity] = _changes.get(identity, 0) + 1


def default_library_path():
    from wordcel.utils.paths import paths
    return Path(paths.data_dir) / "dictionaries"


def key(text, language="ja"):
    from wordcel.language.profiles import get_profile
    return get_profile(language).lookup_key(text)


def language_code(value):
    value = str(value).strip().lower()
    if not re.fullmatch(r"[a-z]{2,3}(?:-[a-z0-9]{2,8})*", value):
        raise ValueError("Enter a language code such as ja, tr, en, de or zh.")
    return value


def folded(text):
    text = key(text, "tr").replace("ı", "i")
    return "".join(c for c in unicodedata.normalize("NFD", text)
                   if not unicodedata.combining(c))


def _compatible_forms(rows, candidate, language, folded_key=None):
    single_turkish_word = language == "tr" and len(candidate.split()) == 1
    for target, labels in rows:
        # Turkish form packs can index only the last word of a compound.
        # Retain joined/spaced spelling variants with the same letters.
        if single_turkish_word:
            words = target.split()
            if len(words) > 1:
                joined = "".join(words)
                matches = joined == candidate if folded_key is None else folded(joined) == folded_key
                if not matches:
                    continue
        yield target, labels


class _FormPaths:
    def __init__(self, keys):
        self.depths = dict.fromkeys(keys, 0)
        self.paths = {}

    def remember(self, candidate, target, raw):
        depth = self.depths[candidate] + 1
        # Homographic lemmas can redirect back to themselves or each other.
        # Keep equally short analyses, without appending cyclic detours.
        if self.depths.get(target, depth) < depth:
            return
        if self.depths.get(target, depth) > depth:
            self.paths.pop(target, None)
        self.depths[target] = depth
        labels = tuple(json.loads(raw)) or ("inflected form",)
        paths = self.paths.setdefault(target, [])
        for parent in tuple(self.paths.get(candidate, [()])):
            path = parent + labels
            if path not in paths and len(paths) < 8:
                paths.append(path)

    def inflections(self):
        return {target: paths[0] if len(paths) == 1 else (" OR ".join(" · ".join(p) for p in paths),)
                for target, paths in self.paths.items() if paths}


@dataclass(frozen=True)
class Entry:
    id: str
    term: str
    reading: str
    source: str
    language: str
    definitions: tuple
    rules: tuple = ()
    route: str = "exact"
    frequencies: tuple = ()
    inflection: tuple = ()
    pitches: tuple = ()
    morphology: tuple = ()
    lookup_length: int = 0

    def glosses(self):
        from wordcel.dictionary.structured_content import StructuredContentConverter
        return StructuredContentConverter().extract_glosses(list(self.definitions))


def resource_identity(metadata):
    if metadata.get("resource_id"):
        return metadata["resource_id"]
    from .catalog import recommendations
    for recommended in recommendations(metadata["language"]):
        index_url = metadata.get("index_url", "")
        recommended_index = recommended.index_url or recommended.url.removesuffix(".zip") + ".json"
        if recommended.matches(metadata) and (not index_url or index_url == recommended_index):
            return recommended.identity
    source = metadata.get("index_url") or metadata["title"]
    return hashlib.sha256((metadata["language"] + ":" + source).encode()).hexdigest()


def import_yomitan(archive, directory=None, language=None, progress=None, cancelled=None, warnings=None,
                  resource_id=None, source=None, expected_language=None, expected_metadata=None, origin="imported"):
    """Read one bank at a time, then atomically publish a complete pack.

    Existing packs stay readable during imports. The archive hash makes reimport
    idempotent; revisions with the same title are selected by installation time.
    """
    from wordcel.dictionary.plain_content import extract_glosses
    archive = Path(archive)
    directory = Path(directory or default_library_path())
    directory.mkdir(parents=True, exist_ok=True)
    digest = hashlib.sha256()
    with archive.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    sha = digest.hexdigest()
    # Language belongs to the pack identity when a legacy archive omits it.
    from .archive import DictionaryArchive
    with DictionaryArchive(archive) as zf:
        if "index.json" not in zf.namelist():
            if any(name.lower().endswith(".zip") for name in zf.namelist()):
                raise ValueError("Extract this bundle and import its dictionary ZIPs.")
            raise ValueError("Dictionary ZIP has no index.json.")
        index = json.loads(zf.read("index.json"))
        source_language = language_code(language or index.get("sourceLanguage") or "ja")
        from wordcel.language.profiles import get_profile
        lookup_key = lru_cache(maxsize=16384)(get_profile(source_language).lookup_key)

        @lru_cache(maxsize=1024)
        def form_labels(labels):
            return json.dumps(labels, ensure_ascii=False)

        if expected_language and (source_language != expected_language or
                                 index.get("sourceLanguage", expected_language) != expected_language):
            raise ValueError("Replacement dictionary must use the same language.")
        title = index.get("title")
        if not isinstance(title, str) or not title.strip():
            raise ValueError("Dictionary index has no title.")
        if index.get("format", index.get("version")) not in (1, 2, 3):
            raise ValueError("Unsupported Yomitan dictionary version.")
        destination = directory / f"{source_language}-{sha}.sqlite3"
        assets = destination.with_suffix(".assets")
        if destination.resolve().parent != directory.resolve() or not assets.resolve().is_relative_to(directory.resolve()):
            raise ValueError("Dictionary pack paths must stay inside its library.")
        if destination.exists():
            with closing(sqlite3.connect(destination)) as existing:
                existing_metadata = dict(existing.execute("SELECT key,value FROM metadata"))
            if resource_id and resource_identity(existing_metadata) != resource_id:
                raise ValueError("This ZIP is already installed as another dictionary.")
            from .media import IMAGE_SUFFIXES, assets_ready
            has_images = any(Path(name).suffix.lower() in IMAGE_SUFFIXES for name in zf.namelist())
            media_ready = assets_ready(existing_metadata, directory, destination.stem)
            forms_ready = source_language != "ar" or (existing_metadata.get("form_metadata_version") == "1"
                                                       and existing_metadata.get("arabic_alias_version") == "1")
            if (existing_metadata.get("schema_version") == "3" and forms_ready
                    and existing_metadata.get("definition_tags_version") == "1" and (not has_images or media_ready)):
                if progress:
                    progress(f"Importing {title} · 100%")
                return destination
        banks = sorted((n for n in zf.namelist() if re.fullmatch(r"term_bank_\d+\.json", n)),
                       key=lambda n: int(n[10:-5]))
        metadata_banks = [n for n in zf.namelist() if re.fullmatch(r"(?:term_meta|kanji)_bank_\d+\.json", n)]
        if not banks and not metadata_banks:
            raise ValueError("No definitions, forms, frequency, pitch or kanji banks found.")
        total_steps = len(banks) + len(metadata_banks) + 1
        if source_language == "ja":
            total_steps += sum(name.startswith("term_meta_") for name in metadata_banks)
        completed_banks, last_percent = 0, 0
        if progress:
            progress(f"Importing {title} · 0%")

        def bank_progress(current, total):
            nonlocal completed_banks, last_percent
            percent = int(100 * (completed_banks + (current / total if total else 1)) / total_steps)
            if progress and percent != last_percent:
                progress(f"Importing {title} · {percent}%")
            last_percent = percent
            if current == total:
                completed_banks += 1

        fd, temporary = tempfile.mkstemp(prefix=".import-", suffix=".sqlite3.tmp", dir=directory)
        os.close(fd)
        db = sqlite3.connect(temporary)
        from .media import ArchiveImages
        asset_staging = Path(tempfile.mkdtemp(prefix=".import-assets-", dir=directory))
        images = ArchiveImages(zf, asset_staging, destination.stem, cancelled)
        from .metadata import definition_tags, tagged_definitions
        published_assets = published_pack = False
        repaired_images = []
        count = redirects = 0
        try:
            tag_labels = definition_tags(zf)
            db.executescript("""
                PRAGMA journal_mode=OFF;
                PRAGMA synchronous=OFF;
                PRAGMA cache_size=-16384;
                CREATE TABLE metadata(key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE terms(id INTEGER PRIMARY KEY, term TEXT, reading TEXT,
                    key TEXT, reading_key TEXT, folded TEXT, score REAL, rules TEXT, definitions TEXT);
                CREATE TABLE forms(key TEXT, folded TEXT, target TEXT, labels TEXT, reading_key TEXT, rules TEXT);
                CREATE TABLE frequencies(key TEXT, reading_key TEXT, rank REAL, label TEXT);
                CREATE TABLE kanji(character TEXT PRIMARY KEY, data TEXT);
                CREATE TABLE pitches(key TEXT, reading_key TEXT, reading TEXT, data TEXT);
                CREATE VIRTUAL TABLE gloss_search USING fts5(gloss, content='');
            """)
            for name in banks:
                if cancelled and cancelled():
                    raise InterruptedError("Dictionary import cancelled.")
                with zf.open(name) as stream:
                    rows = json.load(stream)
                if not isinstance(rows, list):
                    raise ValueError(f"Invalid term bank: {name}")
                terms, forms, glosses = [], [], []
                for row_number, row in enumerate(rows):
                    if row_number % 1000 == 0:
                        if cancelled and cancelled():
                            raise InterruptedError("Dictionary import cancelled.")
                        bank_progress(row_number, len(rows))
                    if (not isinstance(row, list) or len(row) < 6 or
                            not isinstance(row[0], str) or not isinstance(row[1], str) or
                            not isinstance(row[5], list)):
                        raise ValueError(f"Invalid dictionary entry in {name}")
                    term, reading, definitions = row[0], row[1], row[5]
                    images.prepare(definitions)
                    canonical = lookup_key(term)
                    if not canonical:
                        continue
                    term_folded = folded(term)
                    regular = []
                    for definition in definitions:
                        if isinstance(definition, list):
                            if definition and isinstance(definition[0], str):
                                labels = definition[1] if len(definition) > 1 and isinstance(definition[1], list) else []
                                forms.append((canonical, term_folded, lookup_key(definition[0]),
                                              form_labels(tuple(s for s in labels if isinstance(s, str))),
                                              lookup_key(reading), str(row[3] or "")))
                                redirects += 1
                        else:
                            regular.append(definition)
                    if not regular:
                        continue
                    plain_gloss = " ".join(extract_glosses(regular))
                    regular = tagged_definitions(regular, row[2], tag_labels)
                    count += 1
                    terms.append((count, term, reading, canonical, lookup_key(reading),
                                  term_folded, float(row[4] or 0), str(row[3] or ""),
                                  json.dumps(regular, ensure_ascii=False, separators=(",", ":"))))
                    glosses.append((count, plain_gloss))
                db.executemany("INSERT INTO terms VALUES(?,?,?,?,?,?,?,?,?)", terms)
                db.executemany("INSERT INTO forms VALUES(?,?,?,?,?,?)", forms)
                db.executemany("INSERT INTO gloss_search(rowid,gloss) VALUES(?,?)", glosses)
                bank_progress(len(rows), len(rows))
            from .metadata import frequency_rows, kanji_rows
            frequency_count = kanji_count = 0
            for term, reading, rank, label in frequency_rows(zf, source_language, cancelled, bank_progress):
                db.execute("INSERT INTO frequencies VALUES(?,?,?,?)",
                           (key(term, source_language), key(reading, source_language), rank, label))
                frequency_count += 1
                if frequency_count % 10000 == 0 and cancelled and cancelled():
                    raise InterruptedError("Dictionary import cancelled.")
            for character, data in kanji_rows(zf, cancelled, bank_progress):
                db.execute("INSERT OR REPLACE INTO kanji VALUES(?,?)",
                           (character, json.dumps(data, ensure_ascii=False, separators=(",", ":"))))
                kanji_count += 1
            from .pitch import pitch_rows
            pitch_count = 0
            if source_language == "ja":
                for term, reading, data in pitch_rows(zf, cancelled, bank_progress):
                    db.execute("INSERT INTO pitches VALUES(?,?,?,?)", (key(term), key(reading), reading,
                               json.dumps(data, ensure_ascii=False, separators=(",", ":"))))
                    pitch_count += 1
            if not (count or redirects or frequency_count or kanji_count or pitch_count):
                raise ValueError("Dictionary contains no usable definitions, forms, frequencies, pitch or kanji.")
            if expected_metadata:
                for kind, value in (("entries", count), ("forms", redirects), ("frequencies", frequency_count),
                                    ("kanji", kanji_count), ("pitches", pitch_count)):
                    if int(expected_metadata.get(kind, 0)) > 0 and not value:
                        raise ValueError("Replacement is missing the installed dictionary's " + kind + ".")
                if expected_metadata.get("target_language", "") != str(index.get("targetLanguage", "")):
                    raise ValueError("Replacement dictionary must use the same definition language.")
            if progress:
                progress(f"Indexing {title} · {last_percent}%")
            if source_language == "ar":
                from wordcel.language.arabic import spelling
                db.create_function("arabic_key", 1, spelling, deterministic=True)
                db.executescript("""
                    CREATE TABLE arabic_terms(alias TEXT, term_id INTEGER, PRIMARY KEY(alias,term_id)) WITHOUT ROWID;
                    CREATE TABLE arabic_forms(alias TEXT, form_id INTEGER, PRIMARY KEY(alias,form_id)) WITHOUT ROWID;
                    INSERT OR IGNORE INTO arabic_terms SELECT arabic_key(term),id FROM terms;
                    INSERT OR IGNORE INTO arabic_terms SELECT arabic_key(reading),id FROM terms WHERE reading<>'';
                    INSERT OR IGNORE INTO arabic_forms SELECT arabic_key(key),rowid FROM forms;
                    INSERT OR IGNORE INTO arabic_forms SELECT arabic_key(reading_key),rowid FROM forms WHERE reading_key<>'';
                """)
                if cancelled and cancelled():
                    raise InterruptedError("Dictionary import cancelled.")
            db.executescript("""
                CREATE INDEX term_key ON terms(key);
                CREATE INDEX term_reading ON terms(reading_key);
                CREATE INDEX term_folded ON terms(folded);
                CREATE INDEX form_key ON forms(key);
                CREATE INDEX form_reading_key ON forms(reading_key);
                CREATE INDEX form_folded ON forms(folded);
                CREATE INDEX frequency_key ON frequencies(key,reading_key);
                CREATE INDEX pitch_key ON pitches(key,reading_key);
            """)
            imported_at = time_ns()
            # Windows timestamps can tie across fast imports. Keep revisions ordered.
            for previous in directory.glob("*.sqlite3"):
                try:
                    with closing(sqlite3.connect(previous.resolve().as_uri() + "?mode=ro", uri=True)) as old:
                        stamp = old.execute("SELECT value FROM metadata WHERE key='imported_at_ns'").fetchone()
                        if stamp:
                            imported_at = max(imported_at, int(stamp[0]) + 1)
                except (sqlite3.Error, OSError, ValueError):
                    pass
            metadata = dict(schema_version="3", imported_at_ns=str(imported_at), title=title, language=source_language,
                            target_language=str(index.get("targetLanguage", "")),
                            frequency_mode=str(index.get("frequencyMode", "rank-based")),
                            revision=str(index.get("revision", "")), sha256=sha,
                            entries=str(count), forms=str(redirects), form_metadata_version="1", definition_tags_version="1",
                            frequencies=str(frequency_count), kanji=str(kanji_count), pitches=str(pitch_count))
            metadata.update(index_url=str(index.get("indexUrl", "")), download_url=str(index.get("downloadUrl", "")),
                            source=str(source or index.get("url", "")), publisher=str(index.get("author", "")))
            if source_language == "ar":
                metadata["arabic_alias_version"] = "1"
            metadata["resource_id"] = resource_id or resource_identity(metadata)
            metadata["origin"] = origin
            metadata["checksum_warnings"] = json.dumps(sorted(zf.checksum_warnings))
            metadata.update(media_version="1", images=str(len(images.imported)),
                            image_files=json.dumps(sorted(image[0] for image in images.imported.values())),
                            image_failures=str(len(images.requested) - len(images.imported)))
            db.executemany("INSERT INTO metadata VALUES(?,?)", metadata.items())
            db.commit()
            if db.execute("PRAGMA quick_check").fetchone()[0] != "ok":
                raise ValueError("Dictionary integrity check failed.")
            if cancelled and cancelled():
                raise InterruptedError("Dictionary import cancelled.")
            db.close()
            if images.imported and not assets.exists():
                os.replace(asset_staging, assets)
                published_assets = True
            elif images.imported:
                for image in asset_staging.iterdir():
                    target = assets / image.name
                    if not target.exists():
                        os.replace(image, target)
                        repaired_images.append(target)
            if destination.exists():
                # Explicit reimport rebuilds from the ZIP; no old-schema migration.
                # SQLite's backup keeps the file usable by existing Windows readers.
                with closing(sqlite3.connect(temporary)) as rebuilt, closing(sqlite3.connect(destination)) as existing:
                    rebuilt.backup(existing)
            else:
                os.replace(temporary, destination)
            published_pack = True
            library_changed(directory)
            if warnings is not None:
                warnings.extend(sorted(zf.checksum_warnings))
            if progress:
                progress(f"Importing {title} · 100%")
        finally:
            db.close()
            if os.path.exists(temporary):
                os.unlink(temporary)
            if asset_staging.exists():
                shutil.rmtree(asset_staging)
            if published_assets and not published_pack:
                shutil.rmtree(assets)
            if not published_pack:
                for image in repaired_images:
                    image.unlink(missing_ok=True)
    return destination


class Library:
    """Open on the querying thread; no dictionary-sized Python collections."""
    def __init__(self, directory=None):
        self.directory = Path(directory or default_library_path())
        self._identity = os.path.normcase(os.path.abspath(self.directory))
        self.packs = []
        self.errors = []
        self.revision = 0
        self.preferences = None
        self.refresh()

    def close(self):
        for _, _, db in self.packs:
            db.close()
        self.packs = []

    def refresh(self):
        self.revision += 1
        self._change_revision = _changes.get(self._identity, 0)
        self.close()
        self._signature = self._inventory_signature()
        self.errors = []
        selected = {}
        try:
            preferences = json.loads((self.directory / "preferences.json").read_text(encoding="utf-8"))
        except (OSError, ValueError):
            preferences = {}
        if not isinstance(preferences, dict):
            preferences = {}
        preferences = self.preferences if self.preferences is not None else preferences
        disabled = preferences.get("disabled", [])
        order = preferences.get("order", [])
        disabled = disabled if isinstance(disabled, list) else []
        order = order if isinstance(order, list) else []
        packs = {name: modified for name, modified, _ in self._signature if name.endswith(".sqlite3")}
        for name, modified in sorted(packs.items(), key=lambda item: item[1], reverse=True):
            path = self.directory / name
            if path.with_suffix(".removing").exists():
                continue
            db = None
            try:
                db = sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)
                db.row_factory = sqlite3.Row
                db.execute("PRAGMA cache_size=-2048")
                metadata = dict(db.execute("SELECT key,value FROM metadata"))
                if metadata.get("schema_version") != "3":
                    raise ValueError("Unsupported dictionary pack; reimport its ZIP")
                metadata["resource_id"] = resource_identity(metadata)
                identity = metadata["resource_id"]
                previous = selected.get(identity)
                if previous:
                    previous_time = int(previous[1].get("imported_at_ns", packs[previous[0].name]))
                    if previous_time >= int(metadata.get("imported_at_ns", modified)):
                        db.close()
                        continue
                    previous[2].close()
                    self.packs.remove(previous)
                metadata["enabled"] = path.name not in disabled and identity not in disabled
                selected[identity] = (path, metadata, db)
                self.packs.append(selected[identity])
            except (OSError, sqlite3.Error, ValueError, KeyError) as error:
                if db:
                    db.close()
                self.errors.append(f"{path.name}: {error}")
        self.packs.sort(key=lambda p: (next((order.index(key) for key in (p[1]["resource_id"], p[0].name)
                                           if key in order), len(order)), p[1]["title"]))
        self._next_inventory_check = monotonic() + 2

    def _inventory_signature(self):
        mark("inventory", self.revision)
        files = [*self.directory.glob("*.sqlite3"), *self.directory.glob("*.removing")]
        preferences = self.directory / "preferences.json"
        if preferences.exists():
            files.append(preferences)
        signature = []
        for path in files:
            try:
                stat = path.stat()
                signature.append((path.name, stat.st_mtime_ns, stat.st_size))
            except FileNotFoundError:
                pass
        return tuple(sorted(signature))

    def set_preferences(self, preferences):
        if self.preferences != preferences:
            self.preferences = preferences
            self.refresh()

    def refresh_if_changed(self):
        if _changes.get(self._identity, 0) != self._change_revision:
            self.refresh()
            return True
        if monotonic() < self._next_inventory_check:
            return False
        self._next_inventory_check = monotonic() + 2
        if self._inventory_signature() != self._signature:
            self.refresh()
            return True
        return False

    def _active(self, language, target_language=None):
        return [(path, meta, db) for path, meta, db in self.packs
                if meta["enabled"] and meta["language"] == language
                and (target_language is None or meta.get("target_language") == target_language)]

    @staticmethod
    def _entry(path, meta, row, route):
        return Entry(f"{path.stem}:{row['id']}", row["term"], row["reading"],
                     meta["title"], meta["language"], tuple(json.loads(row["definitions"])),
                     tuple(row["rules"].split()), route)

    def lookup(self, text, language="ja", limit=60, *, tolerant=True, target_language=None):
        """Return indexed matches; limit=None retains all records for lexical ranking."""
        term = key(text, language)
        if not term or len(term) > 2000:
            return ()
        packs = self._active(language, target_language)
        if language == "ar":
            from .arabic_forms import lookup_forms
            return self._with_frequencies(lookup_forms(self, packs, term, limit), language)
        keys = {term: "exact"}
        if language == "ja":
            hiragana = "".join(chr(ord(c) - 0x60) if "ァ" <= c <= "ヶ" else c for c in term)
            katakana = "".join(chr(ord(c) + 0x60) if "ぁ" <= c <= "ゖ" else c for c in term)
            keys.update({hiragana: "exact", katakana: "exact"})
        forms = _FormPaths(keys)
        folded_key = folded(term) if language == "tr" and tolerant else None
        result, spelling_forms = self._form_matches(packs, keys, language, limit, forms, folded_key)
        if folded_key is not None:
            # A single indexed query fixes any number of missing Turkish accents.
            folded_keys = {term: "spelling"}
            for target, labels in _compatible_forms(spelling_forms, term, language, folded_key):
                forms.remember(term, target, labels)
                folded_keys[target] = "form spelling"
            result += self._lookup_keys(packs, folded_keys, limit, fold=True, inflections=forms.inflections())
        unique = {}
        for entry in result:
            unique.setdefault(entry.id, entry)
        if not unique and language == "ru" and tolerant:
            # Russian commonly omits the dots on ё. Keep existing indexed packs
            # and form redirects; bound combinations for pasted passages.
            positions = [i for i, char in enumerate(term) if char in "её"]
            if len(positions) <= 6:
                for mask in range(1, 1 << len(positions)):
                    variant = list(term)
                    for bit, position in enumerate(positions):
                        if mask & (1 << bit):
                            variant[position] = "ё" if term[position] == "е" else "е"
                    for entry in self.lookup("".join(variant), language, limit, tolerant=False,
                                             target_language=target_language):
                        route = "form spelling" if entry.route == "form" else "spelling"
                        unique.setdefault(entry.id, replace(entry, route=route))
                    if limit is not None and len(unique) >= limit:
                        break
            return tuple(list(unique.values())[:limit])
        return self._with_frequencies(tuple(list(unique.values())[:limit]), language)

    def _form_matches(self, packs, keys, language, limit, forms, folded_key):
        frontier = set(keys)
        for _ in range(3):
            following = set()
            for _, _, db in packs:
                for candidate in sorted(frontier):
                    rows = db.execute("SELECT target,labels FROM forms WHERE key=? LIMIT 64", (candidate,))
                    for row in _compatible_forms(rows, candidate, language):
                        forms.remember(candidate, row[0], row[1])
                        if row[0] not in keys and len(keys) < 128:
                            keys[row[0]] = "form"
                            following.add(row[0])
            if not following:
                break
            frontier = following
        entries = self._lookup_keys(packs, keys, limit, inflections=forms.inflections())
        spelling_forms = []
        if folded_key is not None:
            for _, _, db in packs:
                spelling_forms.extend(db.execute("SELECT target,labels FROM forms WHERE folded=? LIMIT 64", (folded_key,)))
        return entries, spelling_forms

    def _with_frequencies(self, entries, language):
        cache = {}
        result = []
        for entry in entries:
            identity = (entry.term, entry.reading)
            if identity not in cache:
                cache[identity] = (self.frequencies(*identity, language),
                                   self.pitches(*identity) if language == "ja" else ())
            result.append(replace(entry, frequencies=cache[identity][0], pitches=cache[identity][1]))
        return tuple(result)

    def pitches(self, term, reading=""):
        from .pitch import Pitch
        result = []
        # Kana-only terms may omit the reading. Never attach another reading's accent.
        reading = reading or term
        def variants(text):
            return tuple(dict.fromkeys((key(text), key("".join(
                chr(ord(c) - 0x60) if "ァ" <= c <= "ヶ" else c for c in text)), key("".join(
                chr(ord(c) + 0x60) if "ぁ" <= c <= "ゖ" else c for c in text)))))
        for _, meta, db in self._active("ja"):
            if not int(meta.get("pitches", 0)):
                continue
            for term_key in variants(term):
                for reading_key in variants(reading):
                    for row in db.execute("SELECT reading,data FROM pitches WHERE key=? AND reading_key=?",
                                          (term_key, reading_key)):
                        data = json.loads(row[1])
                        result.append(Pitch(meta["title"], row[0], data["position"], tuple(data["nasal"]),
                                            tuple(data["devoice"]), tuple(data["tags"])))
        return tuple(dict.fromkeys(result))

    def frequencies(self, term, reading="", language="ja"):
        from .metadata import Frequency
        result = []
        for _, meta, db in self._active(language):
            if not int(meta.get("frequencies", 0)):
                continue
            for row in db.execute("SELECT rank,label,reading_key FROM frequencies WHERE key=? AND reading_key IN ('',?)",
                                  (key(term, language), key(reading, language))):
                result.append(Frequency(meta["title"], row[0], row[1], row[2], meta.get("frequency_mode", "rank-based")))
        return tuple(dict.fromkeys(result))

    def kanji_info(self, text, limit=12):
        from .kanji import KanjiEntry, kanji_characters
        characters = kanji_characters(text, limit)
        result = []
        for character in characters:
            for _, meta, db in self._active("ja"):
                if not int(meta.get("kanji", 0)):
                    continue
                row = db.execute("SELECT data FROM kanji WHERE character=?", (character,)).fetchone()
                if row:
                    data = json.loads(row[0])
                    result.append(KanjiEntry(character=character, source=meta["title"],
                        onyomi=tuple(data.get("onyomi", ())), kunyomi=tuple(data.get("kunyomi", ())),
                        meanings=tuple(data.get("meanings", ())), tags=tuple(data.get("tags", ())),
                        stats=tuple(data.get("stats", {}).items())))
        return tuple(result)

    def _lookup_keys(self, packs, keys, limit, fold=False, inflections=None):
        result = []
        row_limit = -1 if limit is None else limit
        # Direct spellings precede form-derived entries across all dictionaries.
        for candidate, route in keys.items():
            for path, meta, db in packs:
                aliased = set()
                if fold:
                    rows = db.execute("SELECT * FROM terms WHERE folded=? ORDER BY score DESC,id LIMIT ?",
                                      (folded(candidate), row_limit))
                else:
                    rows = db.execute("SELECT * FROM terms WHERE key=? OR reading_key=? ORDER BY score DESC,id LIMIT ?",
                                      (candidate, candidate, row_limit))
                rows = list(rows)
                if meta.get("arabic_alias_version") == "1" and not fold:
                    from wordcel.language.arabic import spelling, has_vowels, compatible_vowels
                    existing = {row["id"] for row in rows}
                    rows.extend(row for row in db.execute(
                        "SELECT t.* FROM arabic_terms a JOIN terms t ON t.id=a.term_id "
                        "WHERE a.alias=? ORDER BY t.score DESC,t.id LIMIT ?", (spelling(candidate), row_limit))
                                if row["id"] not in existing)
                    aliased = {row["id"] for row in rows} - existing
                    if has_vowels(candidate):
                        rows = [row for row in rows if not has_vowels(row["reading"] or row["term"])
                                or compatible_vowels(candidate, row["reading"] or row["term"])]
                result.extend(replace(self._entry(path, meta, row,
                                      ("form spelling" if route == "form" else "spelling") if row["id"] in aliased else route),
                                      inflection=(inflections or {}).get(candidate, ()) if route.startswith("form") else ())
                              for row in rows)
        return result

    def reverse(self, text, language="ja", limit=30, *, exact_gloss=False):
        """English gloss search, with quoted tokens instead of raw FTS syntax."""
        words = re.findall(r"[^\W_]+", text, re.UNICODE)[:12]
        if not words:
            return ()
        query = " AND ".join('"' + word.replace('"', '""') + '"' for word in words)
        plain = " ".join(words).lower()
        result = self._reverse_rows(self._active(language), query, plain, limit, exact_gloss)
        return self._with_frequencies(tuple(result[:limit]), language)

    def _reverse_rows(self, packs, query, plain, limit, exact_gloss):
        result = []
        meaning_match = """EXISTS(SELECT 1 FROM json_tree(t.definitions) j WHERE j.type='text' AND
            (lower(j.value) IN (?,?) OR lower(j.value) LIKE ? OR lower(j.value) LIKE ?
             OR lower(j.value) LIKE ? OR lower(j.value) LIKE ?))"""
        for path, meta, db in packs:
            clause = f"AND {meaning_match} ORDER BY" if exact_gloss else f"ORDER BY {meaning_match} DESC,"
            rows = db.execute(f"""SELECT t.* FROM gloss_search g JOIN terms t ON t.id=g.rowid
                WHERE gloss_search MATCH ? {clause}
                t.score DESC, length(t.term), rank LIMIT ?""",
                (query, plain, 'to ' + plain, plain + ";%", plain + " (%", 'to ' + plain + " (%", plain + ",%", limit))
            result.extend(self._entry(path, meta, row, "English gloss") for row in rows)
        return result

    def suggest(self, text, language="tr", limit=8):
        """Bounded typo candidates; normalized accent recovery happens in lookup."""
        text = folded(text) if language == "tr" else key(text, language)
        if not 2 <= len(text) <= 40 or not text.isalpha():
            return ()
        variants = {text[:i] + text[i + 1:] for i in range(len(text))}
        variants.update(text[:i] + text[i + 1] + text[i] + text[i + 2:] for i in range(len(text) - 1))
        if language == "tr":
            for char in "abcdefghijklmnopqrstuvwxyz":
                variants.update(text[:i] + char + text[i + 1:] for i in range(len(text)))
                variants.update(text[:i] + char + text[i:] for i in range(len(text) + 1))
        variants = sorted(variants - {text})
        found = set()
        column = "folded" if language == "tr" else "key"
        for _, _, db in self._active(language):
            for start in range(0, len(variants), 400):
                batch = variants[start:start + 400]
                placeholders = ",".join("?" for _ in batch)
                found.update(r[0] for r in db.execute(
                    f"SELECT term FROM terms WHERE {column} IN ({placeholders}) LIMIT 40", batch))
        return tuple(sorted(found, key=lambda w: (abs(len(w) - len(text)), w))[:limit])


def remove_dictionary(directory, filename, refresh, cancelled):
    """Remove all revisions of one pack after readers release Windows file handles."""
    root = Path(directory or default_library_path()).resolve()
    target = (root / filename).resolve()
    if target.parent != root or target.suffix != ".sqlite3":
        raise ValueError("Choose an installed dictionary.")
    def identity(path):
        with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
            metadata = dict(db.execute("SELECT key,value FROM metadata"))
            return resource_identity(metadata)
    selected = identity(target)
    paths = []
    for path in root.glob("*.sqlite3"):
        if path.resolve().parent != root:
            continue
        try:
            if identity(path) == selected:
                paths.append(path)
        except (sqlite3.Error, KeyError):
            continue
    markers = [path.with_suffix(".removing") for path in paths]
    try:
        for marker in markers:
            marker.touch()
        library_changed(root)
        refresh()
        deadline = monotonic() + 15
        remaining = list(paths)
        while remaining:
            if cancelled.is_set():
                raise InterruptedError("Removal cancelled.")
            for path in remaining[:]:
                try:
                    path.unlink(missing_ok=True)
                    assets = path.with_suffix(".assets")
                    if assets.resolve().is_relative_to(root) and assets.is_dir():
                        shutil.rmtree(assets)
                    remaining.remove(path)
                except PermissionError:
                    if monotonic() >= deadline:
                        raise OSError("The dictionary is still open. Close Wordcel subtitle lookups or other readers and retry.")
            if remaining:
                cancelled.wait(.05)
    finally:
        for marker in markers:
            marker.unlink(missing_ok=True)
        library_changed(root)
        refresh()


def save_preferences(directory, disabled, order):
    directory = Path(directory)
    directory.mkdir(parents=True, exist_ok=True)
    fd, temporary = tempfile.mkstemp(prefix=".preferences-", dir=directory)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(dict(disabled=list(disabled), order=list(order)), stream, ensure_ascii=False)
        os.replace(temporary, directory / "preferences.json")
        library_changed(directory)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)
