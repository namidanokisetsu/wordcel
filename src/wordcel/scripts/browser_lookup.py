"""Private newline-delimited lookup protocol for the local subtitle player."""
from dataclasses import replace
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import sys
from threading import Event, Thread
from urllib.parse import unquote

from PyQt6.QtCore import QEventLoop, QObject, QSettings, QTimer, pyqtSignal

from wordcel.anki import AnkiClient, load_settings, media_value
from wordcel.config.config import config
from wordcel.config.profiles import dictionary_preferences, profile_ids, profile_language
from wordcel.dictionary.search import SearchEngine
from wordcel.dictionary.wiktionary_sections import SECTIONS
from wordcel.gui.gloss_content import _GlossConverter, normalize_definitions
from wordcel.gui.lookup_render import render_result
from wordcel.gui.profile_appearance import load_appearance
from wordcel.gui.profile_preferences import parts_of_speech_visible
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


class PopupDocument(HTMLParser):
    """Turn Wordcel's rendered HTML into elements safe to build in a content script."""

    tags = set("a b br div em h2 hr i li ol p small span strong sub sup table tbody td th thead tr u ul".split())
    styles = set("background-color color font-size font-style font-weight margin margin-top margin-bottom "
                 "padding border-width border-style border-color".split())
    value = re.compile(r"(?:#[0-9a-fA-F]{6}|(?:-?\d+(?:\.\d+)?(?:px|em)? ?){1,4}|"
                       r"bold|normal|italic|solid|none)")

    def __init__(self, html):
        super().__init__()
        self.nodes = []
        self.stack = [("", self.nodes)]
        self.in_style = False
        self.feed(html)
        self.close()

    def handle_starttag(self, tag, attributes):
        if tag == "style":
            self.in_style = True
        if tag not in self.tags:
            return
        attrs = dict(attributes)
        if tag == "a" and "href" not in attrs:
            return
        options = {}
        if attrs.get("class") in {"source", "part-of-speech", "metadata"}:
            options["class"] = attrs["class"]
        styles = {}
        for declaration in (attrs.get("style") or "").split(";"):
            key, _, value = (part.strip() for part in declaration.partition(":"))
            if key in self.styles and self.value.fullmatch(value):
                styles[key] = value
        if styles:
            options["style"] = styles
        if tag == "a":
            href = attrs.get("href") or ""
            if re.fullmatch(r"collapse:\d+:\d+|details:\d+:\d+:\d+|inflections:\d+", href):
                options["action"] = href
                options["open"] = attrs.get("title") == "Collapse"
            elif href.startswith("frequency:"):
                options["title"] = unquote(href.removeprefix("frequency:"))
        children = []
        self.stack[-1][1].append(["span" if tag == "a" else tag, options, children])
        if tag not in {"br", "hr"}:
            self.stack.append((tag, children))

    def handle_endtag(self, tag):
        if tag == "style":
            self.in_style = False
        for index in range(len(self.stack) - 1, 0, -1):
            if self.stack[index][0] == tag:
                del self.stack[index:]
                break

    def handle_data(self, data):
        if not self.in_style:
            self.stack[-1][1].append(data)


class BrowserLookup:
    def __init__(self, directory=None, settings=None):
        self.settings = settings if settings is not None else QSettings("wordcel", "wordcel")
        warmup()
        self.engine = SearchEngine(directory)
        self.audio = None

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
        if request["action"] == "audio":
            entries = groups.get((request.get("term"), request.get("reading", "")))
            if not entries:
                raise ValueError("Look up this word again before playing it.")
            self.play_audio(entries[0], profile)
            return {}
        if request["action"] != "lookup":
            raise ValueError("Unknown lookup action.")

        load_appearance(self.settings, profile)
        prefix = f"profiles/{profile}/"
        sense_limit = self.settings.value(prefix + "preview_definitions", 3, int)
        view = request.get("view")
        if view in ("peek", "pinned"):
            preview = view == "peek"
            mode = "preview" if preview else "pinned"
            details = request.get("details", [])
            if (not isinstance(details, list) or len(details) > 64
                    or any(not isinstance(key, str) or not re.fullmatch(
                        r"details:\d{1,3}:\d{1,3}:\d{1,5}|inflections:\d{1,3}", key) for key in details)):
                raise ValueError("Invalid dictionary details.")
            titles = {meta["resource_id"]: meta["title"] for _, meta, _ in self.engine.library.packs}
            hidden_sections = {}
            for section in SECTIONS:
                for identity in self.settings.value(prefix + f"hidden_{section}_dictionaries", [], type=list):
                    hidden_sections.setdefault(titles.get(identity, identity), set()).add(section)
            html = render_result(
                result, preview=preview, compact=preview, show_source=False,
                dictionary_labels=self.settings.value(prefix + "dictionary_labels", True, bool),
                grammar=self.settings.value(prefix + mode + "_grammar", not preview, bool),
                preview_frequency=self.settings.value(prefix + "preview_frequency", True, bool),
                pinned_frequency=self.settings.value(prefix + "pinned_frequency", True, bool),
                combine_frequencies=self.settings.value(prefix + "combine_frequencies", True, bool),
                preview_definitions=sense_limit or 3,
                details_expanded={key.removeprefix("details:") for key in details},
                parts_of_speech=parts_of_speech_visible(self.settings, profile, preview),
                hidden_sections=hidden_sections,
                inline_unnamed_details=True,
                compact_sources={entry.source for entry in result.entries if "tureng" in entry.source.casefold()},
            )
            entries = [{"term": term, "reading": reading} for term, reading in groups]
            return dict(self.popup_options(options, prefix), entries=entries, content=PopupDocument(html).nodes)

        # Plain definition lists are still available to callers of the original protocol.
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
        return dict(self.popup_options(options, prefix), entries=entries,
                    message=result.message or ("No entry found." if not entries else ""))

    def popup_options(self, options, prefix):
        return {
            "anki": options.available,
            "cursorExit": {
                "enabled": self.settings.value(prefix + "close_on_cursor_leave", False, bool),
                "margin": max(0, self.settings.value(prefix + "cursor_close_margin", 60, int)),
            },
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
        clip = self.audio.current_clip if self.audio else None
        note = export_note(entries, request["context"], request.get("selection", ""),
                           options, encountered=word, extra_media=media, audio_clip=clip)
        return {"note": note, "sentence_audio": "sentence_audio" in media}

    def play_audio(self, entry, profile):
        from PyQt6.QtMultimedia import QMediaPlayer
        from PyQt6.QtTextToSpeech import QTextToSpeech
        from wordcel.gui.lookup_audio import LookupAudio
        if self.audio is None:
            self.audio = LookupAudio()
        loop = QEventLoop()
        poll = QTimer(loop)
        timeout = QTimer(loop)
        error = None

        def complete(message=None):
            nonlocal error
            error = message
            loop.quit()

        def check_playback():
            player, speech = self.audio.player, self.audio.speech
            if (player.playbackState() == QMediaPlayer.PlaybackState.PlayingState
                    or speech and speech.state() == QTextToSpeech.State.Speaking):
                complete()

        poll.timeout.connect(check_playback)
        timeout.setSingleShot(True)
        timeout.timeout.connect(lambda: complete("Pronunciation did not start."))
        self.audio.failed.connect(complete)
        try:
            self.audio.play(entry, 0, self.settings, profile)
            if error is None:
                poll.start(25)
                timeout.start(12000)
                loop.exec()
            if error:
                self.audio.cancel()
                raise ValueError(error)
        finally:
            self.audio.failed.disconnect(complete)


class RequestPipe(QObject):
    requested = pyqtSignal(str)
    closed = pyqtSignal()

    def __init__(self, lookup, output):
        super().__init__()
        self.lookup = lookup
        self.output = output
        self.responded = Event()
        self.requested.connect(self.respond)

    def read(self):
        for line in sys.stdin:
            self.responded.clear()
            self.requested.emit(line)
            self.responded.wait()
        self.closed.emit()

    def respond(self, line):
        try:
            response = {"ok": True, **self.lookup.handle(json.loads(line))}
        except Exception as error:
            response = {"ok": False, "error": str(error)[:240]}
        try:
            print(json.dumps(response, ensure_ascii=False), file=self.output, flush=True)
        finally:
            self.responded.set()


def main():
    # Keep dependency diagnostics out of the response stream.
    from PyQt6.QtWidgets import QApplication
    app = QApplication(["wordcel-browser-lookup", "-platform", "offscreen"])
    output, sys.stdout = sys.stdout, sys.stderr
    lookup = BrowserLookup()
    # An idle helper must release Windows file handles when the desktop removes a pack.
    library_updates = QTimer(app)
    library_updates.timeout.connect(lookup.engine.refresh_if_changed)
    library_updates.start(500)
    pipe = RequestPipe(lookup, output)
    pipe.closed.connect(app.quit)
    Thread(target=pipe.read, name="browser-lookup-input", daemon=True).start()
    try:
        app.exec()
    finally:
        library_updates.stop()
        if lookup.audio:
            lookup.audio.shutdown()
        lookup.engine.close()


if __name__ == "__main__":
    main()
