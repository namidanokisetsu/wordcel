use super::{lower, Analysis, Graph};
use crate::{inventory::Library, lookup::Entry, Result};
use indexmap::{IndexMap, IndexSet};
use lru::LruCache;
use regex::Regex;
use std::{cell::RefCell, num::NonZeroUsize, sync::LazyLock};

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"[\pL\p{Nl}\p{No}][\pL\pN_\u0300-\u036f]*(?:['’ʼ][\pL\pN_\u0300-\u036f]+)?|\d+(?:[.,]\d+)*(?:['’ʼ][\pL\p{Nl}\p{No}]+)?|[^\s\pL\pN_]"
).unwrap()
});

pub struct Analyzer {
    graph: Graph,
    words: RefCell<LruCache<String, Vec<Analysis>>>,
}

impl Analyzer {
    pub fn bundled() -> Result<Option<Self>> {
        Ok(Graph::bundled()?.map(|graph| Self {
            graph,
            words: RefCell::new(LruCache::new(NonZeroUsize::new(4096).unwrap())),
        }))
    }

    fn readings(&self, surface: &str) -> Vec<Analysis> {
        if !surface.chars().next().is_some_and(crate::language::letter)
            || surface.chars().count() > 64
        {
            return vec![];
        }
        if let Some(readings) = self.words.borrow_mut().get(surface) {
            return readings.clone();
        }
        let mut readings = self.graph.analyse(surface);
        if let Some((head, _)) = surface.split_once(['\'', '’', 'ʼ']) {
            if head.chars().next().is_some_and(char::is_uppercase) {
                readings.retain(|r| r.pos1 == "PROPN" && lower(&r.lemma) == lower(head));
                if readings.is_empty() {
                    readings.push(Analysis {
                        lemma: head.into(),
                        pos1: "PROPN".into(),
                        pos2: "Prop".into(),
                        imperative: false,
                        aorist: false,
                        paths: vec![],
                    });
                }
            }
        }
        self.words
            .borrow_mut()
            .put(surface.into(), readings.clone());
        readings
    }

    pub fn candidates(&self, text: &str, start: usize, end: usize) -> Vec<Analysis> {
        let mut offset = 0;
        let mut prev_end = 0;
        let mut surfaces = vec![];
        let mut target = None;
        for token in TOKENS.find_iter(text) {
            offset += text[prev_end..token.start()].chars().count();
            let next = offset + token.as_str().chars().count();
            if offset == start && next == end {
                target = Some(surfaces.len());
            }
            surfaces.push(token.as_str());
            if target.is_some_and(|i| surfaces.len() >= i + 3) {
                break;
            }
            prev_end = token.end();
            offset = next;
        }
        let Some(target) = target else { return vec![] };
        let first = target.saturating_sub(32);
        let surfaces = &surfaces[first..];
        let target = target - first;
        let readings: Vec<_> = surfaces.iter().map(|s| self.readings(s)).collect();
        let mut previous: Option<&Analysis> = None;
        for i in 0..=target {
            let own = &readings[i];
            if own.is_empty() {
                previous = None;
                continue;
            }
            let surface = surfaces[i];
            let begins = || {
                surfaces[..i]
                    .iter()
                    .rev()
                    .find(|s| {
                        !(s.chars().count() == 1 && "-‐‑‒–—―\"'“”„‟«»‘’‚‛‹›([{".contains(**s))
                    })
                    .is_none_or(|s| matches!(*s, "." | "!" | "?" | "…" | ":"))
            };
            let proper = surface.chars().next().is_some_and(char::is_uppercase)
                && surface.chars().any(char::is_lowercase)
                && !begins();
            let name = proper
                .then(|| {
                    own.iter()
                        .position(|r| r.pos2 == "Prop" && lower(&r.lemma) == lower(surface))
                })
                .flatten();
            let following = surfaces.get(i + 1).copied().unwrap_or("");
            let mut pick = name.unwrap_or(0);
            let determiner = previous.is_some_and(|p| p.pos1 == "DET");
            if name.is_none()
                && following == "!"
                && !matches!(own[0].lemma.as_str(), "var" | "yok")
                && !determiner
            {
                pick = own.iter().position(|r| r.imperative).unwrap_or(0);
            } else if name.is_none()
                && readings
                    .get(i + 1)
                    .and_then(|r| r.first())
                    .is_some_and(|r| r.pos1 == "PART")
            {
                let aorist = own.iter().position(|r| r.aorist).unwrap_or(0);
                let suffix = own[aorist].lemma.strip_prefix(&own[0].lemma);
                let bare = matches!(lower(following).as_str(), "mi" | "mı" | "mu" | "mü");
                if !(bare
                    && (matches!(suffix, Some("lamak" | "lemek"))
                        || determiner && !readings[i - 1].iter().any(|r| r.pos1 == "PRON")))
                {
                    pick = aorist;
                }
            }
            if i == target {
                let mut rows = own.clone();
                rows[..=pick].rotate_right(1);
                return rows;
            }
            previous = Some(&own[pick]);
        }
        vec![]
    }

    pub(crate) fn rank_forms(
        &self,
        entries: &mut [Entry],
        text: &str,
        context: Option<(&str, usize, usize)>,
    ) {
        let Some(first) = entries.first() else { return };
        if first.route != "form"
            || entries.iter().any(|e| e.route == "exact")
            || !entries
                .iter()
                .any(|e| e.route == "form" && e.term != first.term)
        {
            return;
        }
        let (sentence, start, end) = context.unwrap_or((text, 0, text.chars().count()));
        if end < start
            || sentence
                .chars()
                .skip(start)
                .take(end - start)
                .ne(text.chars())
        {
            return;
        }
        let readings = self.candidates(sentence, start, end);
        entries.sort_by_key(|e| {
            if e.route != "form" {
                return usize::MAX;
            }
            readings
                .iter()
                .position(|r| r.lemma == e.term)
                .unwrap_or(readings.len())
        });
    }

    pub fn resolve(
        &self,
        library: &Library,
        text: &str,
        context: Option<(&str, usize, usize)>,
    ) -> Result<(Vec<Entry>, Vec<Analysis>)> {
        if library.active("tr", None).is_empty() {
            return Ok((vec![], vec![]));
        }
        let (original, start, end) = context.unwrap_or((text, 0, text.chars().count()));
        if end < start
            || original
                .chars()
                .skip(start)
                .take(end - start)
                .ne(text.chars())
            || end > original.chars().count()
        {
            return Ok((vec![], vec![]));
        }
        let words: Vec<_> = crate::forms::words(text).collect();
        if words.len() > 1 {
            let last = words.last().unwrap();
            let prefix = words[..words.len() - 1].join(" ");
            for r in self
                .candidates(original, end - last.chars().count(), end)
                .into_iter()
                .filter(|r| r.pos1 == "VERB")
            {
                let mut entries = library.lookup(
                    &format!("{prefix} {}", r.lemma),
                    "tr",
                    None,
                    Some(60),
                    false,
                )?;
                if !entries.is_empty() {
                    for e in &mut entries {
                        enrich(e, vec![r.clone()]);
                    }
                    return Ok((entries, vec![]));
                }
            }
            return Ok((vec![], vec![]));
        }
        let readings = self.candidates(original, start, end);
        let mut lemmas = IndexMap::<_, Vec<_>>::new();
        for r in readings.iter().filter(|r| r.pos1 != "X") {
            lemmas.entry(&r.lemma).or_default().push(r);
        }
        let mut found = IndexMap::<String, Entry>::new();
        for (lemma, group) in lemmas {
            let entries = library.lookup(lemma, "tr", None, Some(60), false)?;
            let direct = entries.iter().any(|e| e.route == "exact");
            for mut e in entries
                .into_iter()
                .filter(|e| !direct || e.route == "exact")
            {
                let mut attached = found
                    .get(&e.id)
                    .map(|p| p.morphology.clone())
                    .unwrap_or_default();
                for &r in &group {
                    if !attached.contains(r) {
                        attached.push(r.clone());
                    }
                }
                enrich(&mut e, attached);
                found.insert(e.id.clone(), e);
            }
        }
        Ok((found.into_values().take(60).collect(), readings))
    }
}

fn enrich(e: &mut Entry, readings: Vec<Analysis>) {
    e.route = "morphology".into();
    e.inflection.insert(0, grammar(&readings));
    e.morphology = readings;
}

pub fn grammar(readings: &[Analysis]) -> String {
    let mut alternatives = IndexSet::new();
    for path in readings.iter().flat_map(|r| &r.paths) {
        let mut labels = vec![];
        for step in path.iter().skip(1) {
            let id = step.id.as_str();
            if matches!(
                id,
                "Root"
                    | "Noun"
                    | "Adj"
                    | "Verb"
                    | "Pron"
                    | "Adv"
                    | "Conj"
                    | "Punc"
                    | "Postp"
                    | "Det"
                    | "Num"
                    | "Dup"
                    | "Interj"
                    | "Nom"
                    | "Pnon"
            ) || id == "A3sg" && step.surface.is_empty()
            {
                continue;
            }
            let default;
            let label = match id {
                "A1sg" => "1sg",
                "A2sg" => "2sg",
                "A3sg" => "3sg",
                "A1pl" => "1pl",
                "A2pl" => "2pl",
                "A3pl" => "plural",
                "P1sg" => "my",
                "P2sg" => "your",
                "P3sg" => "3sg possessive",
                "P1pl" => "our",
                "P2pl" => "your (plural)",
                "P3pl" => "3pl possessive",
                "Ness" => "noun derivation",
                "Past" => "past",
                "Narr" => "reported past",
                "Fut" => "future",
                "Prog1" | "Prog2" => "progressive",
                "Pres" => "present",
                "Cond" => "conditional",
                "Imp" => "imperative",
                "Neces" => "necessitative",
                "Zero" => "conversion",
                "Inf1" => "infinitive",
                "Inf2" | "Inf3" => "verbal noun",
                _ => {
                    let mut name = String::new();
                    let mut lower = false;
                    for c in step.name.chars() {
                        if lower && c.is_ascii_uppercase() {
                            name.push(' ')
                        }
                        name.extend(c.to_lowercase());
                        lower = c.is_ascii_lowercase();
                    }
                    default = name;
                    &default
                }
            };
            labels.push(if step.surface.is_empty() {
                label.into()
            } else {
                format!("-{} ({label})", step.surface)
            });
        }
        if !labels.is_empty() {
            alternatives.insert(labels.join(" · "));
        }
    }
    if alternatives.is_empty() {
        "base form".into()
    } else {
        alternatives.into_iter().collect::<Vec<_>>().join(" OR ")
    }
}

#[test]
fn ambiguous_dictionary_forms_follow_the_sentence() {
    let Some(analyzer) = Analyzer::bundled().unwrap() else {
        return;
    };
    let entry = |term: &str| Entry {
        term: term.into(),
        route: "form".into(),
        id: String::new(),
        reading: String::new(),
        language: "tr".into(),
        source: String::new(),
        definitions: vec![],
        rules: vec![],
        frequencies: vec![],
        inflection: vec![],
        pitches: vec![],
        morphology: vec![],
        lookup_length: 0,
    };
    let sentence = "Artık bu ülkede en vasıfsız işe bile torpil yetmiyor.";
    let mut entries = [entry("işemek"), entry("iş")];
    let start = sentence.split_once("işe").unwrap().0.chars().count();
    analyzer.rank_forms(&mut entries, "işe", Some((sentence, start, start + 3)));
    assert_eq!(entries[0].term, "iş");
    analyzer.rank_forms(&mut entries, "işe", Some(("işe!", 0, 3)));
    assert_eq!(entries[0].term, "işemek");
}
