"""Use the desktop profiles, search engine and renderer for the WebView."""
import base64
from functools import lru_cache
from io import BytesIO
import json
import re
import sys

from PyQt6.QtCore import Qt
from PyQt6.QtGui import QKeySequence

from wordcel.config.config import config
from wordcel.config.profiles import dictionary_preferences, profile_ids, profile_language, profile_name
from wordcel.dictionary.media import IMAGE_URI, resolve_image
from wordcel.gui.lookup_render import render_result
from wordcel.gui.popup_style import surface_colors
from wordcel.gui.popup_shortcuts import popup_bindings
from wordcel.gui.profile_appearance import load_appearance
from wordcel.gui.profile_preferences import dictionary_display_titles, lookup_render_options
from wordcel.gui.typography import bundled_family
from wordcel.language.morphology import model_available
from wordcel.language.profiles import default_partner, get_profile, is_sentence, visible_profiles
from wordcel.utils.timing import mark


def profile_menu(engine, settings, requested, installed):
    imported = sorted(engine.languages())
    if installed:
        active = settings.value("profile", "")
        if active and active not in imported:
            imported.append(active)
        profiles = profile_ids(settings) or visible_profiles(settings, imported)
        if not profiles:
            raise ValueError("No Wordcel profiles or dictionaries found.")
        selected = requested or (active if active in profiles else profiles[0])
        if selected not in profiles:
            raise ValueError("Unknown installed profile.")
    else:
        selected = requested or ("tr" if "tr" in imported or not imported else imported[0])
        profiles = sorted(set(imported) | {selected})
    return {identity: profile_name(settings, identity) for identity in profiles}, selected


def _appearance():
    colors = surface_colors(config.color_background, config.color_foreground)
    return dict(background=config.color_background, foreground=config.color_foreground,
                headword=config.color_highlight_word, reading=config.color_highlight_reading,
                font=config.font_family, muted=colors["muted"], border=colors["border"],
                bodySize=config.font_size_definitions, headingSize=config.font_size_header)


def _browser_shortcut(binding):
    sequence = QKeySequence(binding)
    if sequence.isEmpty():
        return None
    chord = sequence[0]
    modifiers = chord.keyboardModifiers()
    ctrl = bool(modifiers & Qt.KeyboardModifier.ControlModifier)
    meta = bool(modifiers & Qt.KeyboardModifier.MetaModifier)
    if sys.platform == "darwin":
        ctrl, meta = meta, ctrl
    key = QKeySequence(chord.key().value).toString(QKeySequence.SequenceFormat.PortableText)
    return [key.lower(), ctrl, meta, bool(modifiers & Qt.KeyboardModifier.AltModifier),
            bool(modifiers & Qt.KeyboardModifier.ShiftModifier)]


@lru_cache(maxsize=2)
def _png_data(path, modified, size):
    from PIL import Image

    # The importer normalizes assets to RGBA PNGs with these maximum dimensions.
    try:
        with Image.open(path, formats=["PNG"]) as image:
            if image.width > 1280 or image.height > 4096:
                return None
            with BytesIO() as data:
                image.convert("RGBA").save(data, format="PNG")
                return "data:image/png;base64," + base64.b64encode(data.getbuffer()).decode("ascii")
    except (OSError, ValueError, SyntaxError, Image.DecompressionBombError):
        return None


def _images(library, entries, html):
    if "wordcel-image:" not in html:
        return {}
    uris = set(re.findall(r'<img\b[^>]*\bsrc="(wordcel-image:[^"]+)"', html))
    owners = {entry.id.partition(":")[0] for entry in entries}
    packs = {path.stem: meta for path, meta, _ in library.packs if path.stem in owners}
    manifests, images = {}, {}
    root = library.directory.resolve()
    for uri in uris:
        match = IMAGE_URI.fullmatch(uri)
        if not match or match[1] not in packs:
            continue
        pack, filename = match.groups()
        try:
            if pack not in manifests:
                names = json.loads(packs[pack].get("image_files", "[]"))
                manifests[pack] = set(names) if isinstance(names, list) else set()
            if filename not in manifests[pack]:
                continue
            path = resolve_image(root, uri)
            if path != root / (pack + ".assets") / filename:
                continue
            stat = path.stat()
            data = _png_data(path, stat.st_mtime_ns, stat.st_size)
            if data:
                images[uri] = data
        except (OSError, ValueError, TypeError, RuntimeError):
            continue
    return images


class PopupLookup:
    def __init__(self, engine, settings):
        self.engine = engine
        self.settings = settings
        self.profile = None

    def select(self, identity):
        if identity != self.profile:
            self.language = profile_language(self.settings, identity)
            self.partner = self.settings.value(f"profiles/{identity}/target", default_partner(self.language))
            self.morphology = model_available(self.language)
            library = self.engine.library
            before = library.revision
            library.set_preferences(dictionary_preferences(self.settings, identity))
            if library.revision != before:
                self.engine.cache.clear()
            load_appearance(self.settings, identity, default_font=bundled_family)
            self.appearance = _appearance()
            self.back_shortcut = _browser_shortcut(popup_bindings(self.settings, identity)["back"])
            self.selection_lookup = self.settings.value(f"profiles/{identity}/selection_lookup", False, bool)
            self.profile = identity

    def lookup(self, request):
        identity, raw, preview = request["language"], request["text"], request["preview"]
        if len(raw) > 2000:
            raise ValueError("Enter at most 2,000 characters.")
        if preview:
            from hover_anchor import hover_anchor
            anchor = hover_anchor(self.settings, identity, request.get("vertical", False), request.get("source"))
        self.select(identity)
        if preview:
            from wordcel.ocr.context import ContextHit
            from wordcel.ocr.lookup import lookup_hit
            policy = get_profile(self.language)
            offset = request["offset"]
            span = next(((a, b) for a, b in policy.word_spans(raw) if a <= offset < b), None)
            if span is None:
                raise ValueError("Point at a word.")
            start, end = span
            query = raw[start:] if policy.word_mode == "unspaced" else raw[start:end]
            result, hit = lookup_hit(self.engine, ContextHit(query, raw, start, end, self.language),
                                     self.language, self.morphology)
            start, end = hit.start, hit.end
        else:
            result = self.engine.search(raw, foreign=self.language, pair=(self.language, self.partner),
                                        exact_only=is_sentence(raw), romaji=True, morphology=self.morphology)
            start = len(raw) - len(raw.lstrip())
            end = start + (result.matched_length or len(raw.strip()))
        mark("lookup_done", request["id"])
        library = self.engine.library
        titles = {meta["resource_id"]: meta["title"] for _, meta, _ in library.packs}
        prefix = f"profiles/{identity}/"
        collapsed = dictionary_display_titles(self.settings, identity, titles, "collapsed")
        expanded = dictionary_display_titles(self.settings, identity, titles, "expanded")

        def render(peek):
            options = lookup_render_options(self.settings, identity, titles, result.entries, peek)
            return render_result(result, **options, web=True, preview=peek,
                                 compact=self.settings.value(prefix + "compact_preview", True, bool),
                                 collapsed=collapsed, expanded=expanded,
                                 show_source=preview and not peek and self.settings.value(prefix + "pinned_sentence", False, bool),
                                 source_text=raw)

        payload = dict(version=1, type="result", id=request["id"], text=raw[start:end] if preview else result.text,
                       source=result.source, target=result.target, context=raw, span=[start, end],
                       entries=[dict(id=e.id, source=e.source, term=e.term, reading=e.reading) for e in result.entries],
                       full=render(False), appearance=self.appearance, backShortcut=self.back_shortcut,
                       selectionLookup=self.selection_lookup)
        if preview:
            payload.update(preview=render(True), anchor=anchor)
        markup = payload["full"]
        if preview and "wordcel-image:" in payload["preview"]:
            markup += payload["preview"]
        payload["images"] = _images(library, result.entries, markup)
        mark("rendered", request["id"])
        return payload
