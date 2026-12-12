"""Small profile preferences shared by settings and lookup surfaces."""
import sys


def default_text_shortcut():
    control = "<cmd>" if sys.platform == "darwin" else "<ctrl>"
    return control + "+<shift>+d"


def shortcut_preset():
    return "Ctrl+Shift+D"


def audio_autoplay_mode(settings, profile):
    return settings.value(f"profiles/{profile}/audio_autoplay_mode", "pin")


def parts_of_speech_visible(settings, profile, preview):
    prefix = f"profiles/{profile}/"
    legacy = settings.value(prefix + "parts_of_speech", True, bool)
    return settings.value(prefix + ("preview_parts_of_speech" if preview else "pinned_parts_of_speech"), legacy, bool)


def dictionary_display_titles(settings, profile, titles, mode):
    choices = settings.value(f"profiles/{profile}/{mode}_dictionaries", [], type=list)
    return {titles.get(identity, identity) for identity in choices}


def lookup_render_options(settings, profile, titles, entries, preview):
    from wordcel.dictionary.wiktionary_sections import hidden_sections

    prefix = f"profiles/{profile}/"
    return dict(
        hidden_sections=hidden_sections(settings, profile, titles, entries),
        preview_frequency=settings.value(prefix + "preview_frequency", True, bool),
        preview_pitch=settings.value(prefix + "preview_pitch", True, bool),
        preview_definitions=settings.value(prefix + "preview_definitions", 3, int),
        pinned_frequency=settings.value(prefix + "pinned_frequency", True, bool),
        pinned_pitch=settings.value(prefix + "pinned_pitch", True, bool),
        dictionary_labels=settings.value(prefix + "dictionary_labels", True, bool),
        parts_of_speech=parts_of_speech_visible(settings, profile, preview),
        grammar=settings.value(prefix + ("preview_grammar" if preview else "pinned_grammar"), False, bool),
        headword_furigana=settings.value(prefix + "headword_furigana", False, bool),
        definition_furigana=settings.value(prefix + "definition_furigana", True, bool),
        combine_frequencies=settings.value(prefix + "combine_frequencies", True, bool),
    )
