"""Recognized wiktionary-to-yomitan disclosure sections."""
from contextlib import closing
from functools import lru_cache
import json
import re
import sqlite3


SECTIONS = {"grammar": "Show grammar sections", "etymology": "Show etymology",
            "examples": "Show examples"}


def is_wiktionary(title):
    return bool(re.match(r"wty-[a-z-]+$", title, re.IGNORECASE)
                or "wiktionary" in title.casefold())


def section_key(profile, kind):
    policy = "hidden" if kind == "examples" else "shown"
    return f"profiles/{profile}/{policy}_{kind}_dictionaries"


def migrate_section_choices(settings, packs):
    from wordcel.config.profiles import profile_ids
    for profile in profile_ids(settings):
        for kind in ("grammar", "etymology"):
            old = f"profiles/{profile}/hidden_{kind}_dictionaries"
            if settings.contains(old):
                # The old list recorded exceptions to a visible default. Keep
                # its choices for installed packs; later imports start hidden.
                hidden = settings.value(old, [], type=list)
                shown = [meta["resource_id"] for _, meta, _ in packs if is_wiktionary(meta["title"])
                         and meta["resource_id"] not in hidden and meta["title"] not in hidden]
                settings.setValue(section_key(profile, kind), shown)
                settings.remove(old)


def hidden_sections(settings, profile, titles, entries):
    sources = {entry.source for entry in entries if is_wiktionary(entry.source)}
    hidden = {}
    if sources:
        for kind in SECTIONS:
            choices = settings.value(section_key(profile, kind), [], type=list)
            exceptions = {titles.get(identity, identity) for identity in choices}
            for source in (sources & exceptions if kind == "examples" else sources - exceptions):
                hidden.setdefault(source, set()).add(kind)
    return hidden


def section_kind(node):
    if not isinstance(node, dict) or node.get("tag") != "details":
        return None
    data = node.get("data")
    marker = data.get("content") if isinstance(data, dict) else None
    return {"details-entry-Grammar": "grammar", "details-entry-Etymology": "etymology",
            "details-entry-examples": "examples"}.get(marker)


def sections_in(node):
    if isinstance(node, list):
        return set().union(*(sections_in(child) for child in node))
    if isinstance(node, dict):
        kind = section_kind(node)
        return sections_in(node.get("content")) | ({kind} if kind else set())
    return set()


@lru_cache(maxsize=128)
def pack_sections(path, modified, size):
    """Called on a settings worker; file identity invalidates cached capabilities."""
    found = set()
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        for (definitions,) in db.execute(
                "SELECT definitions FROM terms WHERE definitions LIKE '%details-entry-%'"):
            found.update(sections_in(json.loads(definitions)))
            if found == SECTIONS.keys():
                break
    return frozenset(found)
