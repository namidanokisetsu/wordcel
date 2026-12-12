use caseless::Caseless;
use unicode_normalization::UnicodeNormalization;

const ALIASES: &[(&str, &[&str])] = &[
    (
        "expression",
        &[
            "word",
            "expression",
            "term",
            "vocabulary",
            "headword",
            "front",
        ],
    ),
    (
        "reading",
        &["reading", "kana", "pronunciation", "wordreading"],
    ),
    ("encountered_form", &["encounteredform", "surfaceform"]),
    ("dictionary_term", &["dictionaryword", "dictionaryterm"]),
    ("glossary-first", &["glossaryfirst", "firstdefinition"]),
    ("glossary", &["definition", "glossary", "meaning", "back"]),
    (
        "popup-selection-text",
        &["popupselectiontext", "chosendefinition"],
    ),
    (
        "kanji-details",
        &["kanji", "kanjidetails", "kanjibreakdown"],
    ),
    ("sentence", &["sentence", "examplesentence", "context"]),
    (
        "sentence_furigana",
        &["sentencefurigana", "furiganasentence", "contextfurigana"],
    ),
    (
        "sentence_translation",
        &["sentencetranslation", "translation", "translatedsentence"],
    ),
    ("picture", &["picture", "screenshot", "image"]),
    (
        "word_audio",
        &["wordaudio", "expressionaudio", "vocabularyaudio", "audio"],
    ),
    ("source", &["source", "dictionary"]),
    (
        "frequency",
        &["frequency", "frequencies", "freqsort", "frequencyrank"],
    ),
    ("pitch", &["pitch", "pitchaccent", "pitchaccents"]),
    ("pitch_positions", &["pitchpositions", "pitchposition"]),
    ("pitch_categories", &["pitchcategories", "pitchcategory"]),
    ("language", &["language"]),
];

// SequenceMatcher chooses the earliest longest contiguous match, then recurses on both sides.
fn matches(name: &[char], alias: &[u8]) -> usize {
    let (mut length, mut left, mut right) = (0, 0, 0);
    for (i, suffix) in name.iter().enumerate() {
        for (j, &letter) in alias.iter().enumerate() {
            if *suffix != char::from(letter) {
                continue;
            }
            let n = name[i..]
                .iter()
                .zip(&alias[j..])
                .take_while(|(a, b)| **a == char::from(**b))
                .count();
            if n > length {
                (length, left, right) = (n, i, j);
            }
        }
    }
    if length == 0 {
        return 0;
    }
    length
        + matches(&name[..left], &alias[..right])
        + matches(&name[left + length..], &alias[right + length..])
}

pub fn suggest(field: &str) -> &'static str {
    let normalized: String = field
        .nfkc()
        .default_case_fold()
        .filter(|c| c.is_alphanumeric())
        .collect();
    if let Some((source, _)) = ALIASES
        .iter()
        .find(|(_, aliases)| aliases.contains(&normalized.as_str()))
    {
        return source;
    }
    let name: Vec<_> = normalized.chars().collect();
    if name.len() < 5 {
        return "";
    }
    let mut best = ("", 0.);
    let mut next = 0_f64;
    for &(source, aliases) in ALIASES {
        let score = aliases
            .iter()
            .map(|alias| {
                let total = (name.len() + alias.len()) as f64;
                if 2. * name.len().min(alias.len()) as f64 / total < 0.78 {
                    return 0.;
                }
                2. * matches(&name, alias.as_bytes()) as f64 / total
            })
            .fold(0., f64::max);
        if score > best.1 {
            next = best.1;
            best = (source, score)
        } else {
            next = next.max(score)
        }
    }
    if best.1 >= 0.86 && best.1 - next >= 0.08 {
        best.0
    } else {
        ""
    }
}
