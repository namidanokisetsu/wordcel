use crate::{
    deconjugator::Deconjugator,
    inventory::Library,
    japanese,
    language::{alphanumeric, unspaced, word_spans},
    lookup::{Entry, Frequency},
    romaji,
    suggestions::TurkishSuggestions,
    Result,
};
use indexmap::IndexSet;
use rusqlite::OptionalExtension;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;

pub struct Search {
    pub library: Library,
    rules: Deconjugator,
    pub(crate) turkish: Option<crate::turkish::Analyzer>,
    turkish_suggestions: Option<TurkishSuggestions>,
}

pub const DEFAULT_SUGGESTION_LIMIT: usize = 15;
pub const MAX_SUGGESTION_LIMIT: usize = 15;

pub struct Query<'a> {
    pub source: Option<&'a str>,
    pub exact_only: bool,
    pub romaji: bool,
    pub max_length: usize,
    pub morphology: bool,
    pub suggestion_limit: Option<usize>,
    /// Whether `text` is still being typed, so suggestions include words that start with it.
    pub completions: bool,
    pub context: Option<(&'a str, usize, usize)>,
}

pub struct SuggestionPreview {
    pub glosses: Vec<String>,
    pub frequencies: Vec<Frequency>,
}

#[derive(Serialize)]
pub struct SearchResult {
    pub text: String,
    pub source: String,
    pub target: String,
    pub entries: Vec<Entry>,
    pub suggestions: Vec<String>,
    #[serde(skip_serializing)]
    pub suggestion_previews: Vec<SuggestionPreview>,
    pub message: String,
    pub kanji: Vec<Value>,
    pub matched_length: usize,
    pub analyses: Vec<crate::turkish::Analysis>,
}

fn collect_glosses(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Array(items) => for item in items { collect_glosses(item, out); },
        Value::Object(object) => {
            if object.get("data").and_then(|d| d.get("content")).and_then(Value::as_str) == Some("gloss")
                && object.get("lang").and_then(Value::as_str) == Some("en") {
                if let Some(text) = object.get("content").and_then(Value::as_str) {
                    let text = text.trim().trim_start_matches([',', ';', '·']).trim();
                    if !text.is_empty() && !out.iter().any(|old| old == text) { out.push(text.to_owned()); }
                }
            } else if let Some(content) = object.get("content") { collect_glosses(content, out); }
        }
        _ => {}
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c| {
        !alphanumeric(c)
            || unicode_general_category::get_general_category(c)
                == unicode_general_category::GeneralCategory::DecimalNumber
    })
    .filter(|s| !s.is_empty())
}

pub fn sentence(text: &str) -> bool {
    words(text).take(3).count() > 2
        || text
            .trim()
            .contains(['。', '！', '？', '!', '?', '\n', '、'])
        || text.trim().ends_with('.')
        || text
            .chars()
            .zip(text.chars().skip(1))
            .any(|(a, b)| a == '.' && b.is_whitespace())
}

fn han_language(s: &str) -> bool {
    matches!(s, "cmn" | "yue") || s.starts_with("zh")
}

impl Search {
    pub fn japanese(
        &self,
        text: &str,
        max_length: usize,
        full_only: bool,
        prefer_spelling: bool,
    ) -> Result<(Vec<Entry>, usize)> {
        japanese::search(
            &self.library,
            &self.rules,
            text,
            max_length,
            full_only,
            prefer_spelling,
        )
    }
    pub fn new(library: Library) -> Self {
        Self {
            library,
            rules: Deconjugator::bundled(),
            turkish: None,
            turkish_suggestions: None,
        }
    }

    pub fn prepare_suggestions(&mut self) -> Result<()> {
        if !self
            .library
            .packs
            .iter()
            .any(|pack| pack.value("language") == "tr")
        {
            self.turkish_suggestions = None;
            return Ok(());
        }
        if let Some(prepared) =
            TurkishSuggestions::prepare(&self.library, self.turkish_suggestions.as_ref())?
        {
            self.prepare_turkish()?;
            self.turkish.as_mut().unwrap().prepare_spelling()?;
            self.turkish_suggestions = Some(prepared);
        }
        Ok(())
    }

    pub fn prepare_turkish(&mut self) -> Result<&crate::turkish::Analyzer> {
        if self.turkish.is_none() {
            self.turkish = Some(crate::turkish::Analyzer::bundled()?);
        }
        Ok(self.turkish.as_ref().unwrap())
    }

    fn detect<'a>(&self, text: &str, foreign: &'a str, partner: &'a str) -> Result<&'a str> {
        let pair = [foreign, partner];
        if text
            .chars()
            .any(|c| matches!(c, '\u{3040}'..='\u{30ff}'|'\u{ff66}'..='\u{ff9f}'))
        {
            return Ok("ja");
        }
        if text.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)) {
            return Ok(if han_language(foreign) {
                foreign
            } else if pair.contains(&"ja") {
                "ja"
            } else if han_language(partner) {
                partner
            } else {
                "ja"
            });
        }
        for (start, end, codes) in [
            ('\u{ac00}', '\u{d7af}', &["ko"][..]),
            ('\u{0400}', '\u{04ff}', &["ru", "uk", "bg"]),
            ('\u{0600}', '\u{06ff}', &["ar", "fa", "ur"]),
            ('\u{0370}', '\u{03ff}', &["el"]),
            ('\u{0590}', '\u{05ff}', &["he", "yi"]),
        ] {
            if text.chars().any(|c| (start..=end).contains(&c)) {
                return Ok(if codes.contains(&foreign) {
                    foreign
                } else if codes.contains(&partner) {
                    partner
                } else {
                    codes[0]
                });
            }
        }
        let words: Vec<_> = words(text).take(12).collect();
        let mut turkish = text.contains(['ğ', 'ı', 'ş', 'Ğ', 'İ', 'Ş']);
        if !words.is_empty() {
            let threshold = words.len().div_ceil(2);
            let hits = |lang, tolerant| -> Result<usize> {
                let mut n = 0;
                for w in &words {
                    n += usize::from(
                        !self
                            .library
                            .lookup(w, lang, None, Some(1), tolerant)?
                            .is_empty(),
                    );
                }
                Ok(n)
            };
            let mut best = ("", 0);
            for lang in pair.into_iter().filter(|l| *l != "en") {
                let score = hits(lang, false)?;
                if score > best.1 {
                    best = (lang, score)
                }
            }
            if best.1 >= threshold {
                return Ok(best.0);
            }
            if !turkish && pair.contains(&"tr") {
                turkish = hits("tr", true)? >= threshold
            }
            if turkish
                && !self
                    .library
                    .reverse(text, foreign, 1, foreign == "tr")?
                    .is_empty()
            {
                turkish = false
            }
        }
        Ok(if turkish { "tr" } else { "en" })
    }

    pub fn query(
        &self,
        text: &str,
        foreign: &str,
        partner: &str,
        options: Query<'_>,
    ) -> Result<SearchResult> {
        let Query {
            source: explicit,
            exact_only,
            romaji: use_romaji,
            max_length,
            morphology,
            suggestion_limit,
            completions,
            context,
        } = options;
        let suggestion_limit = suggestion_limit
            .filter(|_| foreign == "tr")
            .map(|limit| limit.min(MAX_SUGGESTION_LIMIT));
        let turkish_suggestions = self
            .turkish_suggestions
            .as_ref()
            .zip(suggestion_limit.filter(|&limit| limit > 0));
        let text =
            text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c));
        let length = text.chars().count();
        if length > 2000 {
            return Err("Enter at most 2,000 characters.".into());
        }
        let mut entries = Vec::new();
        let mut source = explicit;
        if exact_only {
            let candidates = if let Some(src) = explicit {
                vec![src]
            } else {
                vec![foreign, partner]
            };
            for lang in candidates {
                entries = self.library.lookup(
                    text,
                    lang,
                    (lang != foreign).then_some(foreign),
                    Some(60),
                    false,
                )?;
                if !entries.is_empty() {
                    source = Some(lang);
                    break;
                }
            }
        }
        let detected = match source {
            Some(lang) => lang,
            None => self.detect(text, foreign, partner)?,
        };
        let mut source = if detected == partner {
            partner
        } else {
            foreign
        };
        let mut target = if source == partner { foreign } else { partner };
        let mut matched_length = if entries.is_empty() { 0 } else { length };
        let mut suggestions = vec![];
        let mut analyses = vec![];
        if !text.is_empty() && !exact_only {
            if source == partner && foreign != partner {
                entries = self
                    .library
                    .lookup(text, source, Some(foreign), Some(60), true)?;
                if entries.is_empty() {
                    entries = self.library.reverse(text, foreign, 30, foreign == "tr")?
                }
            } else if source == "ja" {
                (entries, matched_length) =
                    japanese::search(&self.library, &self.rules, text, max_length, false, true)?;
            } else {
                entries = self.library.lookup(text, source, None, Some(60), true)?;
                if entries.is_empty() && source == "ar" {
                    entries = self.library.arabic_recovery(text)?;
                }
                if entries.is_empty() && source == "fa" {
                    let unified = text.replace('ك', "ک").replace('ي', "ی");
                    let variants = IndexSet::from([
                        unified.clone(),
                        text.replace('\u{200c}', ""),
                        unified.replace('\u{200c}', ""),
                    ]);
                    for candidate in variants {
                        if candidate == text {
                            continue;
                        }
                        let matches =
                            self.library
                                .lookup(&candidate, "fa", None, Some(60), false)?;
                        if !matches.is_empty() {
                            entries = matches.into_iter().map(Entry::recovered).collect();
                            break;
                        }
                    }
                }
                if entries.is_empty() && unspaced(source) {
                    let mut previous = 0;
                    let spans = word_spans(text, source);
                    let mut ends = vec![];
                    for (start, end) in spans {
                        if start != previous || end > max_length {
                            break;
                        }
                        if end < length {
                            ends.push(end)
                        }
                        previous = end;
                    }
                    for end in ends.into_iter().rev() {
                        entries = self.library.lookup(
                            &text.chars().take(end).collect::<String>(),
                            source,
                            None,
                            Some(60),
                            false,
                        )?;
                        if !entries.is_empty() {
                            matched_length = end;
                            break;
                        }
                    }
                }
            }
            if morphology && source == "tr" {
                if let Some(analyzer) = &self.turkish {
                    analyzer.refine_forms(
                        &self.library,
                        &mut entries,
                        text,
                        context,
                        (source == partner && foreign != partner).then_some(foreign),
                    )?;
                }
            }
            if entries.is_empty()
                && morphology
                && (source == "tr" || source == partner && foreign == "tr")
            {
                if let Some(analyzer) = &self.turkish {
                    (entries, analyses) = analyzer.resolve(&self.library, text, context)?;
                    if source == partner && (!entries.is_empty() || !analyses.is_empty()) {
                        target = source;
                        source = foreign;
                        matched_length = length;
                    }
                }
            }
            if entries.is_empty() && turkish_suggestions.is_none() && suggestion_limit != Some(0) {
                let limit = suggestion_limit.unwrap_or(8);
                suggestions = self.library.suggest(
                    text,
                    if source == partner { foreign } else { source },
                    limit,
                )?;
                if explicit.is_none() && source == "en" && foreign == "en" {
                    let mut words: IndexSet<_> = self
                        .library
                        .english_completions(text, limit)?
                        .into_iter()
                        .collect();
                    words.extend(suggestions);
                    suggestions = words.into_iter().take(limit).collect();
                }
            } else if !entries.is_empty() && matched_length == 0 {
                matched_length = length
            }
        }
        if use_romaji && foreign == "ja" && (explicit.is_none() || source == "ja") {
            let mut converted = Vec::new();
            let mut full_reading = false;
            for kana in romaji::candidates(text) {
                let (found, matched) = if exact_only {
                    let found = self.library.lookup(&kana, "ja", None, Some(60), true)?;
                    (found, kana.chars().count())
                } else {
                    japanese::search(&self.library, &self.rules, &kana, max_length, true, false)?
                };
                full_reading |= !found.is_empty() && matched == kana.chars().count();
                converted.extend(found);
            }
            if !converted.is_empty() {
                if (source == "ja" && matched_length < length)
                    || (full_reading && entries.iter().all(|entry| entry.route == "English gloss"))
                {
                    entries.clear();
                }
                if entries.is_empty() {
                    source = "ja";
                    target = partner;
                }
                let mut seen: HashSet<_> = entries.iter().map(|e| e.id.clone()).collect();
                entries.extend(converted.into_iter().filter(|e| seen.insert(e.id.clone())));
                suggestions.clear();
                matched_length = length;
            } else if entries.is_empty() && !exact_only {
                let mut corrections = IndexSet::new();
                for kana in romaji::typo_candidates(text) {
                    for entry in self.library.lookup(&kana, "ja", None, Some(4), false)? {
                        corrections.insert(entry.term);
                    }
                    if corrections.len() >= 4 {
                        break;
                    }
                }
                if !corrections.is_empty() {
                    source = "ja";
                    target = partner;
                    suggestions = corrections.into_iter().take(4).collect();
                }
            }
        }
        let mut kanji = vec![];
        if source == "ja" || target == "ja" {
            let chars: IndexSet<_> = if entries.is_empty() {
                text.chars().collect()
            } else {
                entries.iter().flat_map(|e| e.term.chars()).collect()
            };
            kanji = self.library.kanji_rows(chars)?;
        }
        if !entries.is_empty() {
            analyses.clear();
        }
        if let Some((prepared, limit)) =
            turkish_suggestions.filter(|_| source == "tr" || entries.is_empty())
        {
            suggestions = prepared.find(
                &self.library,
                self.turkish.as_ref(),
                text,
                &entries,
                completions,
                limit,
            )?;
        }
        if !exact_only
            && morphology
            && source == "tr"
            && !entries.is_empty()
            && suggestion_limit != Some(0)
        {
            if let Some((prepared, analyzer)) =
                self.turkish_suggestions.as_ref().zip(self.turkish.as_ref())
            {
                let (confident, corrections) =
                    prepared.corrections(&self.library, analyzer, text, &entries)?;
                if !corrections.is_empty() {
                    let mut alternatives: IndexSet<String> = corrections.into_iter().collect();
                    if confident {
                        alternatives.extend(entries.iter().map(|entry| entry.term.clone()));
                        entries.clear();
                        matched_length = 0;
                    }
                    alternatives.extend(suggestions);
                    suggestions = alternatives
                        .into_iter()
                        .take(suggestion_limit.unwrap_or(8))
                        .collect();
                }
            }
        }
        let message = if !analyses.is_empty() {
            let mut alternatives: IndexSet<String> = suggestions.into_iter().collect();
            for lemma in analyses.iter().map(|r| &r.lemma).collect::<IndexSet<_>>() {
                alternatives.extend(
                    self.library
                        .lookup(lemma, "tr", None, Some(60), true)?
                        .into_iter()
                        .map(|e| e.term),
                );
            }
            suggestions = alternatives
                .into_iter()
                .take(suggestion_limit.unwrap_or(8))
                .collect();
            "No dictionary entry."
        } else if !text.is_empty() && entries.is_empty() && suggestions.is_empty() {
            "No entry found."
        } else {
            ""
        };
        let suggestion_previews = if foreign == "tr" {
            self.turkish_suggestion_previews(&suggestions)?
        } else {
            Vec::new()
        };
        Ok(SearchResult {
            text: text.into(),
            source: source.into(),
            target: target.into(),
            entries,
            suggestions,
            suggestion_previews,
            message: message.into(),
            kanji,
            matched_length,
            analyses,
        })
    }
    pub fn set_ocr_related_entries(&self, result: &mut SearchResult) -> Result<()> {
        let primary = result.entries.first().map(|entry| entry.term.as_str());
        result.suggestions = match &self.turkish_suggestions {
            Some(prepared) => prepared.related_entries(&self.library, primary)?.into_iter().take(8).collect(),
            None => Vec::new(),
        };
        result.suggestion_previews = self.turkish_suggestion_previews(&result.suggestions)?;
        Ok(())
    }

    fn turkish_suggestion_previews(&self, words: &[String]) -> Result<Vec<SuggestionPreview>> {
        words.iter().map(|word| {
            let mut preview = SuggestionPreview { glosses: Vec::new(), frequencies: Vec::new() };
            if let Some(entry) = self.library.lookup(word, "tr", None, Some(1), false)?.into_iter().next() {
                for definition in &entry.definitions {
                    collect_glosses(definition, &mut preview.glosses);
                }
                preview.glosses.truncate(4);
                preview.frequencies = entry.frequencies;
            }
            Ok(preview)
        }).collect()
    }

}

impl Library {
    pub fn kanji_rows(&self, chars: IndexSet<char>) -> Result<Vec<Value>> {
        let mut kanji = Vec::new();
        let packs = self.active("ja", None);
        for c in chars.into_iter().filter(|&c| matches!(c as u32, 0x3400..=0x4dbf|0x4e00..=0x9fff|0xf900..=0xfaff|0x20000..=0x2fa1f|0x30000..=0x323af)) {
                for &i in &packs {
                    let pack = &self.packs[i];
                    if pack.value("kanji").parse::<u64>().unwrap_or(0) == 0 {continue}
                    let raw: Option<String> = self.databases[i].prepare_cached("SELECT data FROM kanji WHERE character=?")?.query_row([c.to_string()], |r| r.get(0)).optional()?;
                    if let Some(raw) = raw {
                        let data: Value = serde_json::from_str(&raw)?;
                        let mut row = json!({"character": c, "source": pack.value("title")});
                        for k in ["onyomi","kunyomi","meanings","tags","components","examples"] { row[k] = data.get(k).cloned().unwrap_or_else(|| json!([])); }
                        row["stats"] = json!(data["stats"].as_object().into_iter().flatten().collect::<Vec<_>>());
                        kanji.push(row);
                    }
                }
            }

        Ok(kanji)
    }

}

#[cfg(test)]
mod presentation_tests {
    use super::*;

    #[test]
    fn suggestion_glosses_use_english_headings_without_examples() {
        let definition = json!({"content":[
            {"lang":"en","data":{"content":"gloss"},"content":"beauty"},
            {"lang":"tr","data":{"content":"gloss"},"content":"güzellik"},
            {"lang":"en","data":{"content":"example-translation"},"content":"An example"},
            {"lang":"en","data":{"content":"gloss"},"content":"beauty"}
        ]});
        let mut glosses = Vec::new();
        collect_glosses(&definition, &mut glosses);
        assert_eq!(glosses, ["beauty"]);
    }
}
