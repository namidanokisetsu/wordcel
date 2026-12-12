"""Resolve recognized text through the active language's dictionary lookup."""
from dataclasses import replace

from wordcel.config.config import config
from wordcel.language.profiles import get_profile


def _matched_hit(hit, result, language):
    if result.entries:
        if language == "ja":
            surface = result.entries[0].term
            if hit.text.startswith(surface, hit.start):
                return replace(hit, end=hit.start + len(surface))
        elif get_profile(language).word_mode == "unspaced" and result.matched_length:
            return replace(hit, end=min(len(hit.text), hit.start + result.matched_length))
    return hit


def lookup_hit(engine, hit, language, morphology):
    options = dict(source=language, foreign=language)
    profile = get_profile(language)
    if profile.word_mode == "unspaced":
        options["max_lookup_length"] = config.max_lookup_length
    else:
        for start, end in hit.phrase_spans(config.max_lookup_length):
            surface = hit.text[start:end]
            if language == "tr" and morphology:
                result = engine.search(surface, phrase=True, morphology=True, context=(hit.text, start, end), **options)
            else:
                result = engine.search(" ".join(surface.split()), exact_only=True, **options)
            if result.entries:
                if language == "tr":
                    result = _with_phrase_words(engine, result, profile, hit.text, start, end, morphology, options)
                return result, replace(hit, start=start, end=end, pointed_start=hit.start)
    if morphology:
        options.update(morphology=True, context=(hit.text, hit.start, hit.end))
    result = engine.search(hit.query, **options)
    return result, _matched_hit(hit, result, language)


def _with_phrase_words(engine, result, profile, text, start, end, morphology, options):
    entries = {entry.id: entry for entry in result.entries}
    alternatives = {}
    for left, right in profile.word_spans(text[start:end]):
        left, right = start + left, start + right
        word = engine.search(text[left:right], morphology=morphology, context=(text, left, right), **options)
        if not word.entries:
            continue
        primary = word.entries[0].term, word.entries[0].reading
        for entry in word.entries:
            target = entries if (entry.term, entry.reading) == primary else alternatives
            target.setdefault(entry.id, entry)
    for entry_id, entry in alternatives.items():
        entries.setdefault(entry_id, entry)
    return replace(result, entries=tuple(entries.values()))
