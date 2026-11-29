"""Private newline-delimited lookup protocol for the local subtitle player."""
from dataclasses import replace
from html.parser import HTMLParser
import json
from pathlib import Path
import sys

from PyQt6.QtCore import QSettings

from wordcel.anki import AnkiClient, load_settings, media_value
from wordcel.config.config import config
from wordcel.config.profiles import dictionary_preferences, profile_ids, profile_language
from wordcel.dictionary.search import SearchEngine
from wordcel.gui.gloss_content import _GlossConverter, normalize_definitions
from wordcel.gui.profile_appearance import load_appearance
from wordcel.language.turkish_analyzer import warmup


class GlossText(HTMLParser):
    def __init__(self, html):
        super().__init__()
        self.parts = []
        self.feed(html)
        self.close()

    def handle_starttag(self, tag, attrs):
        if tag in {"li", "br", "p", "div", "tr", "td"}:
            self.parts.append("\n")

    def handle_data(self, data):
        self.parts.append(data)

    def lines(self):
        return [" ".join(line.split()) for line in "".join(self.parts).splitlines() if line.strip()]


class BrowserLookup:
    def __init__(self, directory=None, settings=None):
        self.settings = settings if settings is not None else QSettings("wordcel", "wordcel")
        warmup()
        self.engine = SearchEngine(directory)

    def handle(self, request):
        self.settings.sync()
        active = self.settings.value("profile", "")
        profile = next((item for item in dict.fromkeys((active, *profile_ids(self.settings)))
                        if profile_language(self.settings, item) == "tr"), "tr")
        options = load_settings(self.settings, profile)
        if request.get("action") == "browse":
            note = request.get("note")
            if not options.available or type(note) is not int or note <= 0:
                raise ValueError("No Anki note to open.")
            AnkiClient(options).call("guiBrowse", query=f"nid:{note}")
            return {}

        line, start, end = request["line"], request["start"], request["end"]
        if (not isinstance(line, str) or len(line) > 2000 or type(start) is not int or type(end) is not int
                or not 0 <= start < end <= len(line) or end - start > 64):
            raise ValueError("Invalid subtitle word.")
        word = line[start:end]
        revision = self.engine.library.revision
        self.engine.library.set_preferences(dictionary_preferences(self.settings, profile))
        if self.engine.library.revision != revision:
            self.engine.cache.clear()
        result = self.engine.search(word, source="tr", foreign="tr", morphology=True, context=(line, start, end))
        groups = {}
        for entry in result.entries:
            groups.setdefault((entry.term, entry.reading), []).append(entry)
        if request["action"] == "mine":
            return self.mine(request, options, groups, word)
        if request["action"] != "lookup":
            raise ValueError("Unknown lookup action.")

        load_appearance(self.settings, profile)
        sense_limit = self.settings.value(f"profiles/{profile}/preview_definitions", 3, int)
        entries = []
        for (term, reading), records in list(groups.items())[:6]:
            sources = {}
            for entry in records:
                glosses = sources.setdefault(entry.source, [])
                definitions = normalize_definitions(entry.definitions, entry.source)
                converter = _GlossConverter(preview=True, compact=True, limit=None, language="tr",
                                            term=term, definitions=definitions, preview_definitions=sense_limit,
                                            generic_source=entry.source in {"Turkish Bilingual", "Turkish Monolingual",
                                                                            "Turkish Etymology"})
                for gloss in converter.glosses(definitions):
                    glosses.extend(GlossText(gloss).lines())
            definitions = [{"source": name, "lines": list(dict.fromkeys(glosses))[:12]}
                           for name, glosses in sources.items() if glosses]
            entries.append({"term": term, "reading": reading, "definitions": definitions})
        return {
            "entries": entries,
            "message": result.message or ("No entry found." if not entries else ""),
            "anki": options.available,
            "appearance": {
                "background": config.color_background, "text": config.color_foreground,
                "word": config.color_highlight_word, "muted": config.color_highlight_reading,
                "opacity": config.background_opacity, "family": config.font_family,
                "headingSize": config.font_size_header, "definitionSize": config.font_size_definitions,
            },
        }

    def mine(self, request, options, groups, word):
        if not options.available:
            raise ValueError("Set up Anki in Wordcel’s Turkish profile.")
        entries = groups.get((request.get("term"), request.get("reading", "")))
        if not entries:
            raise ValueError("Look up this word again before adding it.")
        from wordcel.gui.anki import export_note
        fields, media = dict(options.fields), {}
        aliases = {"picture": ("Image", "Picture", "Screenshot"),
                   "sentence_audio": ("SentenceAudio", "Sentence Audio", "Audio")}
        for source, item in request.get("media", {}).items():
            if source not in aliases:
                continue
            field = next((name for name in (item["field"], *aliases[source]) if fields.get(name) == ""), None)
            if field and source not in fields.values():
                fields[field] = source
            if source in fields.values():
                path = Path(item["path"])
                media[source] = media_value(path.read_bytes(), path.suffix[1:])
        options = replace(options, fields=fields, tags=tuple(dict.fromkeys((*options.tags, "shisuko-wordcel"))))
        note = export_note(entries, request["context"], request.get("selection", ""),
                           options, encountered=word, extra_media=media)
        return {"note": note}


def main():
    # Keep dependency diagnostics out of the response stream.
    from PyQt6.QtWidgets import QApplication
    app = QApplication(["wordcel-browser-lookup", "-platform", "offscreen"])
    output, sys.stdout = sys.stdout, sys.stderr
    lookup = BrowserLookup()
    try:
        for line in sys.stdin:
            try:
                response = {"ok": True, **lookup.handle(json.loads(line))}
            except Exception as error:
                response = {"ok": False, "error": str(error)[:240]}
            print(json.dumps(response, ensure_ascii=False), file=output, flush=True)
    finally:
        lookup.engine.close()
        app.quit()


if __name__ == "__main__":
    main()
