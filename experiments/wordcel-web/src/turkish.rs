use crate::{
    inventory::Library,
    lookup::{folded, key, Entry},
    Result,
};
use indexmap::{IndexMap, IndexSet};
use lru::LruCache;
use serde::Serialize;
use std::{cell::RefCell, num::NonZeroUsize};
use unicode_normalization::UnicodeNormalization;
use zeyrek_core::{
    gunzip, Formatter, MorphAnalyzer, Options, Parse, Resources, Sentence, SpellChecker,
    UnigramModel,
};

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
    #[serde(skip)]
    lexical: Option<String>,
}

impl From<Parse> for Analysis {
    fn from(parse: Parse) -> Self {
        Self {
            word: parse.word,
            lemma: parse.lemma,
            pos: parse.pos,
            morphemes: parse.morphemes,
            formatted: parse.formatted,
            lexical: None,
        }
    }
}

pub struct Analyzer {
    formal: Engine,
    tolerant: Engine,
    spelling: Option<(SpellChecker, UnigramModel)>,
}

struct Engine {
    engine: RefCell<MorphAnalyzer>,
    sentences: RefCell<LruCache<String, Vec<CachedSentence>>>,
}

struct CachedSentence {
    sentence: Sentence,
    lexical: IndexMap<usize, Vec<Option<String>>>,
}

#[derive(Default)]
struct Readings {
    analyses: Vec<Analysis>,
    lexical: Option<String>,
    has_context: bool,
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
        tolerant.engine.borrow().analyze_word("kitap")?;
        Ok(Self {
            formal,
            tolerant,
            spelling: None,
        })
    }

    pub(crate) fn prepare_spelling(&mut self) -> Result<()> {
        if self.spelling.is_none() {
            let endings = gunzip(include_bytes!(resource!("tr/endings.gz")))?;
            let model = UnigramModel::from_gzip(include_bytes!(resource!("tr/lm-unigram.gz")))?;
            self.spelling = Some((
                SpellChecker::new(&self.formal.engine.borrow(), &endings),
                model,
            ));
        }
        Ok(())
    }

    pub(crate) fn spelling_suggestions(&self, word: &str) -> Result<Vec<String>> {
        let Some((checker, model)) = &self.spelling else {
            return Ok(vec![]);
        };
        Ok(checker
            .suggest(&self.formal.engine.borrow(), model, word)?
            .into_iter()
            .take(12)
            .collect())
    }

    pub(crate) fn word_probability(&self, word: &str) -> f64 {
        self.spelling
            .as_ref()
            .map_or(0.0, |(_, model)| model.probability(word))
    }

    /// The word with every other owner, so "aklıma" gives "aklına", "aklınıza" and so on.
    pub(crate) fn other_owners(&self, word: &str) -> Result<Vec<String>> {
        const OWNERS: [&str; 6] = ["P3sg", "P2sg", "P2pl", "P1sg", "P1pl", "P3pl"];
        let mut words = Vec::new();
        for engine in [&self.formal, &self.tolerant] {
            let analyzer = engine.engine.borrow();
            for parse in analyzer.analyze_word(word)? {
                let mut morphemes: Vec<_> = parse.morphemes.iter().map(String::as_str).collect();
                let Some(owner) = morphemes.iter().position(|m| OWNERS.contains(m)) else {
                    continue;
                };
                let count = morphemes[..owner]
                    .iter()
                    .rposition(|m| m.starts_with('A') && OWNERS.iter().any(|o| o[1..] == m[1..]));
                // In "kendime" the pronoun itself has the owner's person.
                let reflexive = parse.pos == "Pron";
                // The number can change with the owner: "ellerine sağlık" is "eline sağlık".
                let numbers = match count.map(|i| morphemes[i]) {
                    Some(_) if reflexive => &[""][..],
                    Some("A3pl") => &["A3pl", "A3sg"],
                    Some(_) => &["A3sg", "A3pl"],
                    None => &[""],
                };
                for number in numbers {
                    for person in OWNERS {
                        let own = person.replacen('P', "A", 1);
                        morphemes[owner] = person;
                        let mut morphemes = morphemes.clone();
                        if let Some(count) = count {
                            morphemes[count] = if reflexive { &own } else { number };
                        }
                        for form in analyzer.generate(&parse.lemma, &morphemes)? {
                            let form = turkish_search::key(&form.word);
                            if form != word && !words.contains(&form) {
                                words.push(form);
                            }
                        }
                    }
                }
            }
            if !words.is_empty() {
                break;
            }
        }
        Ok(words)
    }

    /// The infinitive of a negative verb: "girmedi" gives "girmemek" and "alamıyor" "alamamak".
    pub(crate) fn negative_infinitives(&self, word: &str) -> Result<Vec<String>> {
        let analyzer = self.formal.engine.borrow();
        let mut words = Vec::new();
        for parse in analyzer.analyze_word(word)? {
            let Some(end) = parse.morphemes.iter().position(|m| m == "Neg" || m == "Unable") else {
                continue;
            };
            let mut morphemes: Vec<_> = parse.morphemes[..=end].iter().map(String::as_str).collect();
            morphemes.extend(["Inf1", "Noun", "A3sg"]);
            for form in analyzer.generate(&parse.lemma, &morphemes)? {
                let form = turkish_search::key(&form.word);
                if !words.contains(&form) {
                    words.push(form);
                }
            }
        }
        Ok(words)
    }

    pub fn candidates(&self, text: &str, start: usize, end: usize) -> Result<Vec<Analysis>> {
        Ok(self.formal.readings(text, start, end)?.analyses)
    }
}

impl Engine {
    fn new(resources: &Resources, options: Options) -> Result<Self> {
        Ok(Self {
            engine: RefCell::new(MorphAnalyzer::new(resources, options)?),
            sentences: RefCell::new(LruCache::new(NonZeroUsize::new(32).unwrap())),
        })
    }

    fn lexical_lemmas(&self, word: &str, alternatives: &[Parse]) -> Result<Vec<Option<String>>> {
        if !alternatives.iter().any(|p| p.formatted.contains('|')) {
            return Ok(vec![None; alternatives.len()]);
        }
        // The same cached upstream analyses, formatted with their lexical lemmas.
        let mut engine = self.engine.borrow_mut();
        let previous = engine.formatter;
        engine.formatter = Formatter::UniMorph {
            add_lemma_and_surface: true,
        };
        let parsed = engine.analyze_word(word);
        engine.formatter = previous;
        let parsed = parsed?;
        if parsed.len() != alternatives.len() {
            return Ok(vec![None; alternatives.len()]);
        }
        Ok(alternatives
            .iter()
            .zip(parsed)
            .map(|(original, p)| {
                if original.lemma != p.lemma
                    || original.pos != p.pos
                    || original.morphemes != p.morphemes
                {
                    return None;
                }
                let (lemma, _) = p.formatted.split_once('\t')?;
                (lemma != p.lemma).then(|| lemma.to_owned())
            })
            .collect())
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
                    .borrow()
                    .analyze_sentences(&sentence)?
                    .into_iter()
                    .map(|sentence| CachedSentence {
                        sentence,
                        lexical: IndexMap::new(),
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
            if !cached.lexical.contains_key(&i) {
                cached
                    .lexical
                    .insert(i, self.lexical_lemmas(&found.word, &found.analyses)?);
            }
            let lexical = cached.lexical[&i].clone();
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
                .borrow()
                .best_parses(&[&word])?
                .into_iter()
                .next()
                .flatten();
            let alternatives = self.engine.borrow().analyze_word(&word)?;
            let lexical = self.lexical_lemmas(&word, &alternatives)?;
            (best, alternatives, lexical, false)
        };
        let best_lexical = best
            .as_ref()
            .and_then(|p| alternatives.iter().position(|a| a == p))
            .and_then(|i| lexical[i].clone());
        let mut readings = Vec::new();
        for (parse, lexical) in best
            .into_iter()
            .map(|p| (p, best_lexical.clone()))
            .chain(alternatives.into_iter().zip(lexical))
        {
            if parse.pos == "Unk" {
                continue;
            }
            let mut analysis = Analysis::from(parse);
            analysis.lexical = lexical;
            if !readings.contains(&analysis) {
                readings.push(analysis);
            }
        }
        Ok(Readings {
            analyses: readings,
            lexical: best_lexical,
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
        let Some(first) = entries
            .iter()
            .find(|e| matches!(e.route.as_str(), "form" | "form spelling"))
        else {
            return Ok(());
        };
        let rank = matches!(entries[0].route.as_str(), "form" | "form spelling")
            && !entries.iter().any(|e| e.route == "exact");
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
        let start = end - last.chars().count();
        let Ok(readings) = analyzer.readings(sentence, start, end) else {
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
        let terms: IndexSet<_> = entries.iter().map(|e| e.term.clone()).collect();
        for entry in entries
            .iter_mut()
            .filter(|e| matches!(e.route.as_str(), "form" | "form spelling"))
        {
            let matches = |lemma: &str| {
                let candidate = term(lemma);
                candidate == entry.term
                    || !terms.contains(&candidate)
                        && key(&candidate, "tr") == key(&entry.term, "tr")
            };
            entry.morphology = readings
                .analyses
                .iter()
                .filter(|a| matches(&a.lemma) || a.lexical.as_deref().is_some_and(matches))
                .cloned()
                .collect();
        }
        if rank && readings.has_context {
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
            if route == "form" {
                self.prefer_restored_form(entries, last, (sentence, start, end), term);
            }
        }
        if let (true, Some(lemma), Some(best)) = (rank, lexical, readings.analyses.first()) {
            let linked = |lemma: &str| {
                entries
                    .iter()
                    .any(|e| e.route == route && key(&e.term, "tr") == key(lemma, "tr"))
            };
            if linked(&term(&best.lemma)) && !linked(&lemma) {
                let mut recovered = derived_entries(library, &lemma, best, target)?;
                if !recovered.is_empty() {
                    for entry in &mut recovered {
                        entry.morphology = readings
                            .analyses
                            .iter()
                            .filter(|a| {
                                a.lexical
                                    .as_deref()
                                    .is_some_and(|l| key(&term(l), "tr") == key(&lemma, "tr"))
                            })
                            .cloned()
                            .collect();
                    }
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

    fn prefer_restored_form(
        &self,
        entries: &mut [Entry],
        word: &str,
        (sentence, start, end): (&str, usize, usize),
        term: impl Fn(&str) -> String,
    ) {
        let leading = key(&entries[0].term, "tr");
        if !entries.iter().skip(1).any(|e| {
            let candidate = key(&e.term, "tr");
            candidate != leading && folded(&candidate) != candidate
        }) {
            return;
        }
        let Ok(readings) = self.tolerant.readings(sentence, start, end) else {
            return;
        };
        let Some(best) = readings.analyses.first() else {
            return;
        };
        let Some((_, steps)) = best.formatted.split_once("] ") else {
            return;
        };
        let surface: String = steps
            .split(['+', '|', '→'])
            .filter_map(|step| step.split_once(':').map(|(surface, _)| surface))
            .collect();
        let (word, surface) = (key(word, "tr"), key(&surface, "tr"));
        // Restore missing marks without discarding marks present in the OCR text.
        if word == surface
            || folded(&word) != folded(&surface)
            || word.chars().count() != surface.chars().count()
            || !word
                .chars()
                .zip(surface.chars())
                .all(|(a, b)| a == b || a.is_ascii())
        {
            return;
        }
        let preferred = key(&term(best.lexical.as_deref().unwrap_or(&best.lemma)), "tr");
        if preferred != leading && entries.iter().any(|e| key(&e.term, "tr") == preferred) {
            entries.sort_by_cached_key(|e| key(&e.term, "tr") != preferred);
            for entry in entries
                .iter_mut()
                .take_while(|e| key(&e.term, "tr") == preferred)
            {
                entry.morphology.retain(|analysis| analysis != best);
                entry.morphology.insert(0, best.clone());
            }
        }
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
            for mut entry in derived_entries(library, lexical, best, None)? {
                entry.morphology = readings
                    .iter()
                    .filter(|a| a.lexical.as_deref() == Some(lexical.as_str()))
                    .cloned()
                    .collect();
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

// Surface segments and grammatical names from Zeyrek's default formatter.
pub(crate) fn grammar_steps(reading: &Analysis) -> Vec<(&str, &str)> {
    let mut labels = vec![];
    let Some((_, steps)) = reading.formatted.split_once("] ") else {
        return labels;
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
        labels.push((surface, label));
    }
    labels
}

fn grammar(readings: &[Analysis]) -> String {
    let mut alternatives = IndexSet::new();
    for reading in readings {
        let labels: Vec<_> = grammar_steps(reading)
            .into_iter()
            .map(|(surface, label)| {
                if surface.is_empty() {
                    label.into()
                } else {
                    format!("-{surface} ({label})")
                }
            })
            .collect();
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
