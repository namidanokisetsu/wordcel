use crate::{
    inventory::Library,
    lookup::{key, Entry},
    Result,
};
use indexmap::{IndexMap, IndexSet};
use lru::LruCache;
use serde::Serialize;
use std::{cell::RefCell, num::NonZeroUsize};
use unicode_normalization::UnicodeNormalization;
use zeyrek_core::{Formatter, MorphAnalyzer, Options, Parse, Resources, Sentence, WordAnalysis};

macro_rules! resource {
    ($path:literal) => {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/vendor/zeyrek/src/zeyrek/resources/",
            $path
        )
    };
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Analysis {
    pub word: String,
    pub lemma: String,
    pub pos: String,
    pub morphemes: Vec<String>,
    pub formatted: String,
}

impl From<Parse> for Analysis {
    fn from(parse: Parse) -> Self {
        Self {
            word: parse.word,
            lemma: parse.lemma,
            pos: parse.pos,
            morphemes: parse.morphemes,
            formatted: parse.formatted,
        }
    }
}

pub struct Analyzer {
    formal: Engine,
    tolerant: Engine,
}

struct Engine {
    engine: MorphAnalyzer,
    sentences: RefCell<LruCache<String, Vec<CachedSentence>>>,
}

struct CachedSentence {
    sentence: Sentence,
    lexical: Option<Vec<Option<String>>>,
}

#[derive(Default)]
struct Readings {
    analyses: Vec<Analysis>,
    lexical: Option<String>,
    has_context: bool,
}

fn lexical_derivation(analysis: &WordAnalysis) -> Option<String> {
    // UniMorph uses the last lexical derivation as the lemma, including verb infinitives.
    let formatted = Formatter::UniMorph {
        add_lemma_and_surface: true,
    }
    .format(analysis);
    let (lemma, _) = formatted.split_once('\t')?;
    (lemma != analysis.item.lemma).then(|| lemma.to_owned())
}

fn normalized(text: &str) -> String {
    text.nfc().collect::<String>().replace('ʼ', "'")
}

fn byte_offset(text: &str, offset: usize) -> Option<usize> {
    text.char_indices()
        .map(|(i, _)| i)
        .chain([text.len()])
        .nth(offset)
}

impl Analyzer {
    pub fn bundled() -> Result<Self> {
        let resources = Resources {
            lexicon_cache: include_bytes!(resource!("tr/lexicon.cache")).to_vec(),
            graph: include_str!(resource!("tr/morphotactics.txt")).into(),
            informal_graph: include_str!(resource!("tr/morphotactics-informal.txt")).into(),
            abbreviations: include_str!(resource!("tokenization/abbreviations.txt")).into(),
            sentence_boundary_model: include_bytes!(resource!(
                "tokenization/sentence-boundary-model.bin"
            ))
            .to_vec(),
            ordinals: include_str!(resource!("tr/turkish-ordinal-numbers.txt")).into(),
            disambiguation_model: include_bytes!(resource!("tr/ambiguity/model_15k_v25.bin"))
                .to_vec(),
        };
        let formal = Engine::new(&resources, Options::default())?;
        let tolerant = Engine::new(
            &resources,
            Options {
                ignore_diacritics: true,
                informal: true,
                ..Options::default()
            },
        )?;
        // Build Zeyrek's accent-insensitive index on the lookup worker before scanning.
        tolerant.engine.analyze_word("kitap")?;
        Ok(Self { formal, tolerant })
    }

    pub fn candidates(&self, text: &str, start: usize, end: usize) -> Result<Vec<Analysis>> {
        Ok(self.formal.readings(text, start, end)?.analyses)
    }
}

impl Engine {
    fn new(resources: &Resources, options: Options) -> Result<Self> {
        Ok(Self {
            engine: MorphAnalyzer::new(resources, options)?,
            sentences: RefCell::new(LruCache::new(NonZeroUsize::new(32).unwrap())),
        })
    }
    fn readings(&self, text: &str, start: usize, end: usize) -> Result<Readings> {
        let (Some(a), Some(b)) = (byte_offset(text, start), byte_offset(text, end)) else {
            return Ok(Readings::default());
        };
        if a >= b
            || end - start > 64
            || !text[a..b]
                .chars()
                .next()
                .is_some_and(crate::language::letter)
        {
            return Ok(Readings::default());
        }
        // Wordcel uses character offsets; Zeyrek reports UTF-8 byte offsets.
        let prefix = normalized(&text[..a]);
        let word = normalized(&text[a..b]);
        let suffix = normalized(&text[b..]);
        let (start, end) = (prefix.len(), prefix.len() + word.len());
        let sentence = format!("{prefix}{word}{suffix}");
        let mut cache = self.sentences.borrow_mut();
        if !cache.contains(&sentence) {
            cache.put(
                sentence.clone(),
                self.engine
                    .analyze_sentences(&sentence)?
                    .into_iter()
                    .map(|sentence| CachedSentence {
                        sentence,
                        lexical: None,
                    })
                    .collect(),
            );
        }
        let matched = cache.get_mut(&sentence).unwrap().iter_mut().find_map(|s| {
            let i = s
                .sentence
                .words
                .iter()
                .position(|w| w.start == start && w.end == end)?;
            Some((s, i))
        });
        let (best, alternatives, lexical, has_context) = if let Some((cached, i)) = matched {
            let found = &cached.sentence.words[i];
            let has_context = cached
                .sentence
                .words
                .iter()
                .enumerate()
                .any(|(j, word)| j != i && word.word.chars().any(char::is_alphanumeric));
            let lexical = if found.best.formatted.contains('|') {
                if cached.lexical.is_none() {
                    let tokens: Vec<_> = cached
                        .sentence
                        .words
                        .iter()
                        .map(|w| w.word.as_str())
                        .collect();
                    cached.lexical = Some(
                        self.engine
                            .best_analyses(&tokens)?
                            .iter()
                            .map(|a| a.as_ref().and_then(lexical_derivation))
                            .collect(),
                    );
                }
                cached.lexical.as_ref().unwrap()[i].clone()
            } else {
                None
            };
            (
                Some(found.best.clone()),
                found.analyses.clone(),
                lexical,
                has_context,
            )
        } else {
            // Some OCR word boundaries differ from the upstream tokenizer.
            let best = self
                .engine
                .best_parses(&[&word])?
                .into_iter()
                .next()
                .flatten();
            let lexical = if best.as_ref().is_some_and(|p| p.formatted.contains('|')) {
                self.engine
                    .best_analyses(&[&word])?
                    .into_iter()
                    .flatten()
                    .next()
                    .as_ref()
                    .and_then(lexical_derivation)
            } else {
                None
            };
            (best, self.engine.analyze_word(&word)?, lexical, false)
        };
        let mut readings = Vec::new();
        for parse in best.into_iter().chain(alternatives) {
            if parse.pos == "Unk" {
                continue;
            }
            let analysis = Analysis::from(parse);
            if !readings.contains(&analysis) {
                readings.push(analysis);
            }
        }
        Ok(Readings {
            analyses: readings,
            lexical,
            has_context,
        })
    }
}

impl Analyzer {
    pub(crate) fn refine_forms(
        &self,
        library: &Library,
        entries: &mut Vec<Entry>,
        text: &str,
        context: Option<(&str, usize, usize)>,
        target: Option<&str>,
    ) -> Result<()> {
        let Some(first) = entries.first() else {
            return Ok(());
        };
        if !matches!(first.route.as_str(), "form" | "form spelling")
            || entries.iter().any(|e| e.route == "exact")
        {
            return Ok(());
        }
        let Some((sentence, _, end)) = validated_context(text, context) else {
            return Ok(());
        };
        let words: Vec<_> = crate::forms::words(text).collect();
        let Some(&last) = words.last() else {
            return Ok(());
        };
        let prefix = words[..words.len() - 1].join(" ");
        let analyzer = if first.route == "form spelling" {
            &self.tolerant
        } else {
            &self.formal
        };
        let Ok(readings) = analyzer.readings(sentence, end - last.chars().count(), end) else {
            return Ok(());
        };
        let term = |lemma: &str| {
            if prefix.is_empty() {
                lemma.to_owned()
            } else {
                format!("{prefix} {lemma}")
            }
        };
        let lexical = readings.lexical.as_deref().map(term);
        let route = first.route.clone();
        if readings.has_context {
            let mut lemmas = IndexSet::new();
            if let Some(lemma) = &lexical {
                lemmas.insert(lemma.clone());
            }
            for reading in &readings.analyses {
                lemmas.insert(term(&reading.lemma));
            }
            let keys: Vec<_> = lemmas.iter().map(|lemma| key(lemma, "tr")).collect();
            entries.sort_by_cached_key(|e| {
                if e.route != route {
                    return usize::MAX;
                }
                lemmas
                    .get_index_of(&e.term)
                    .or_else(|| {
                        let term = key(&e.term, "tr");
                        keys.iter().position(|k| k == &term)
                    })
                    .unwrap_or(lemmas.len())
            });
        }
        if let (Some(lemma), Some(best)) = (lexical, readings.analyses.first()) {
            let linked = |lemma: &str| {
                entries
                    .iter()
                    .any(|e| e.route == route && key(&e.term, "tr") == key(lemma, "tr"))
            };
            if linked(&term(&best.lemma)) && !linked(&lemma) {
                let mut recovered = derived_entries(library, &lemma, best, target)?;
                if !recovered.is_empty() {
                    recovered.append(entries);
                    let mut seen = IndexSet::new();
                    recovered.retain(|e| seen.insert(e.id.clone()));
                    recovered.truncate(60);
                    *entries = recovered;
                }
            }
        }
        Ok(())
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
        let Some((original, start, end)) = validated_context(text, context) else {
            return Ok((vec![], vec![]));
        };
        let formal =
            Self::resolve_with(&self.formal, library, text, (original, start, end), false)?;
        if !formal.0.is_empty() {
            return Ok(formal);
        }
        let tolerant =
            Self::resolve_with(&self.tolerant, library, text, (original, start, end), true)?;
        if !tolerant.0.is_empty() || formal.1.is_empty() {
            Ok(tolerant)
        } else {
            Ok(formal)
        }
    }

    fn resolve_with(
        analyzer: &Engine,
        library: &Library,
        text: &str,
        (original, start, end): (&str, usize, usize),
        tolerant: bool,
    ) -> Result<(Vec<Entry>, Vec<Analysis>)> {
        let words: Vec<_> = crate::forms::words(text).collect();
        if words.len() > 1 {
            let last = words.last().unwrap();
            let prefix = words[..words.len() - 1].join(" ");
            if tolerant {
                let entries = library.lookup(&words.join(" "), "tr", None, Some(60), true)?;
                if !entries.is_empty() {
                    return Ok((entries, vec![]));
                }
            }
            for r in analyzer
                .readings(original, end - last.chars().count(), end)?
                .analyses
                .into_iter()
                .filter(|r| r.morphemes.first().is_some_and(|m| m == "Verb"))
            {
                let mut entries = library.lookup(
                    &format!("{prefix} {}", r.lemma),
                    "tr",
                    None,
                    Some(60),
                    tolerant,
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
        let Readings {
            analyses: readings,
            lexical,
            ..
        } = analyzer.readings(original, start, end)?;
        let mut lemmas = IndexMap::<_, Vec<_>>::new();
        for r in &readings {
            lemmas.entry(&r.lemma).or_default().push(r);
        }
        let mut found = IndexMap::<String, Entry>::new();
        if let (Some(lexical), Some(best)) = (&lexical, readings.first()) {
            for entry in derived_entries(library, lexical, best, None)? {
                found.insert(entry.id.clone(), entry);
            }
        }
        for (lemma, group) in lemmas {
            let entries = library.lookup(lemma, "tr", None, Some(60), false)?;
            let direct = entries.iter().any(|e| e.route == "exact");
            for mut e in entries
                .into_iter()
                .filter(|e| !direct || e.route == "exact")
            {
                if found.contains_key(&e.id)
                    && lexical
                        .as_ref()
                        .is_some_and(|l| key(l, "tr") == key(&e.term, "tr"))
                {
                    continue;
                }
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

fn derived_entries(
    library: &Library,
    lemma: &str,
    reading: &Analysis,
    target: Option<&str>,
) -> Result<Vec<Entry>> {
    let mut entries = library.lookup(lemma, "tr", target, Some(60), false)?;
    entries.retain(|e| e.route == "exact" && key(&e.term, "tr") == key(lemma, "tr"));
    for entry in &mut entries {
        enrich(entry, vec![reading.clone()]);
        entry.inflection[0] = format!("{} · {}", reading.lemma, entry.inflection[0]);
    }
    Ok(entries)
}

fn validated_context<'a>(
    text: &'a str,
    context: Option<(&'a str, usize, usize)>,
) -> Option<(&'a str, usize, usize)> {
    let (sentence, start, end) = context.unwrap_or((text, 0, text.chars().count()));
    let (a, b) = (byte_offset(sentence, start)?, byte_offset(sentence, end)?);
    (sentence.get(a..b)? == text).then_some((sentence, start, end))
}

fn enrich(e: &mut Entry, readings: Vec<Analysis>) {
    e.route = "morphology".into();
    e.inflection.insert(0, grammar(&readings));
    e.morphology = readings;
}

// Render the upstream default format as the existing compact grammar labels.
fn grammar(readings: &[Analysis]) -> String {
    let mut alternatives = IndexSet::new();
    for reading in readings {
        let mut labels = vec![];
        let Some((_, steps)) = reading.formatted.split_once("] ") else {
            continue;
        };
        for step in steps.split(['+', '|', '→']).skip(1) {
            let (surface, id) = step.split_once(':').unwrap_or(("", step));
            let id = id.strip_suffix("_Informal").unwrap_or(id);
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
            ) || id == "A3sg" && surface.is_empty()
            {
                continue;
            }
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
                "Acc" => "accusative",
                "Dat" => "dative",
                "Loc" => "locative",
                "Abl" => "ablative",
                "Gen" => "genitive",
                "Ins" => "instrumental",
                "Equ" => "equative",
                "Ness" => "noun derivation",
                "Agt" => "agentive",
                "Dim" => "diminutive",
                "Past" => "past",
                "Narr" => "reported past",
                "Fut" => "future",
                "Prog1" | "Prog2" => "progressive",
                "Pres" => "present",
                "Aor" => "aorist",
                "Cond" => "conditional",
                "Imp" => "imperative",
                "Neces" => "necessitative",
                "Zero" => "conversion",
                "Inf1" => "infinitive",
                "Inf2" | "Inf3" => "verbal noun",
                "Neg" => "negative",
                "Pass" => "passive",
                "Caus" => "causative",
                "Able" => "ability",
                "Unable" => "inability",
                "QuesSuffix" => "question",
                "Cop" => "copula",
                "Rel" => "relative",
                "Opt" => "optative",
                "Desr" => "desire",
                "With" => "with",
                "Without" => "without",
                "Become" => "become",
                "Acquire" => "acquire",
                "Related" => "related",
                "Reflex" => "reflexive",
                "Recip" => "reciprocal",
                "PastPart" => "past participle",
                "FutPart" => "future participle",
                "PresPart" => "present participle",
                "NarrPart" => "reported participle",
                "AorPart" => "aorist participle",
                "ByDoingSo" => "by doing so",
                "WithoutHavingDoneSo" => "without having done so",
                "While" => "while",
                "When" => "when",
                "SinceDoingSo" => "since doing so",
                other => other,
            };
            labels.push(if surface.is_empty() {
                label.into()
            } else {
                format!("-{surface} ({label})")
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
