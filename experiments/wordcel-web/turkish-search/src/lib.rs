use indexmap::IndexMap;
use std::collections::{BTreeSet, HashMap};
use symspell_rs::{SymSpell, Verbosity};
use unicode_general_category::{get_general_category, GeneralCategory};
use unicode_normalization::{char::canonical_combining_class, UnicodeNormalization};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const CANDIDATES: i64 = 64;

#[derive(Clone, Copy)]
pub enum Key {
    Exact,
    Folded,
}

pub trait Dictionary {
    fn headwords(&self, key: Key, text: &str, prefix: bool) -> Result<Vec<String>>;
    fn phrase_aliases(&self, key: Key, prefix: &str) -> Result<Vec<String>>;
    fn inflected_forms(&self, folded: &[String]) -> Result<Vec<(String, String)>>;
    fn spelling_suggestions(&self, text: &str) -> Result<Vec<String>>;
    fn resolves_inflection(&self, text: &str) -> Result<bool>;
    fn frequency(&self, word: &str) -> Result<f64>;
    fn probability(&self, word: &str) -> f64;
}

pub fn key(text: &str) -> String {
    text.nfkc()
        .map(|c| match c {
            'I' => 'ı',
            'İ' => 'i',
            '’' | 'ʼ' => '\'',
            _ => c,
        })
        .collect::<String>()
        .trim_matches(space)
        .to_lowercase()
}

pub fn folded(text: &str) -> String {
    key(text)
        .replace('ı', "i")
        .nfd()
        .filter(|&c| canonical_combining_class(c) == 0)
        .collect()
}

fn space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn letter(c: char) -> bool {
    use GeneralCategory::*;
    matches!(
        get_general_category(c),
        UppercaseLetter | LowercaseLetter | TitlecaseLetter | ModifierLetter | OtherLetter
    )
}

fn spelling_word(s: &str) -> bool {
    (3..=40).contains(&s.chars().count()) && s.chars().all(letter)
}

pub fn prefix_end(prefix: &str) -> String {
    format!("{prefix}\u{10ffff}")
}

pub fn edit_variants(chars: &[char], insert_letters: bool) -> Vec<String> {
    let word: String = chars.iter().collect();
    let mut variants = BTreeSet::new();
    for i in 0..=chars.len() {
        let before: String = chars[..i].iter().collect();
        let after: String = chars[i..].iter().collect();
        let rest = after.chars().skip(1).collect::<String>();
        if i < chars.len() {
            variants.insert(format!("{before}{rest}"));
        }
        if i + 1 < chars.len() {
            let mut swapped = chars.to_vec();
            swapped.swap(i, i + 1);
            variants.insert(swapped.iter().collect());
        }
        if insert_letters {
            for c in 'a'..='z' {
                variants.insert(format!("{before}{c}{after}"));
                if i < chars.len() {
                    variants.insert(format!("{before}{c}{rest}"));
                }
            }
        }
    }
    variants.remove(&word);
    variants.into_iter().collect()
}

pub struct Suggestions {
    spelling: SymSpell,
    phrases: HashMap<String, Vec<String>>,
}

impl Suggestions {
    pub fn new(words: impl IntoIterator<Item = String>) -> Self {
        let mut spelling = SymSpell::new(2, None, 7, 1);
        let mut phrases: HashMap<String, Vec<String>> = HashMap::new();
        let words: BTreeSet<_> = words.into_iter().map(|word| key(&word)).collect();
        for word in words {
            if spelling_word(&word) {
                spelling.create_dictionary_entry(folded(&word), 1);
            } else if word.contains(' ') {
                for token in word
                    .split(space)
                    .filter(|token| token.chars().count() >= 2)
                    .collect::<BTreeSet<_>>()
                {
                    phrases.entry(token.into()).or_default().push(word.clone());
                }
            }
        }
        for entries in phrases.values_mut() {
            entries.sort_by_key(|word| word.chars().count());
        }
        Self { spelling, phrases }
    }

    pub fn find(
        &self,
        dictionary: &impl Dictionary,
        text: &str,
        primary: Option<&str>,
        alternatives: impl IntoIterator<Item = String>,
        limit: usize,
    ) -> Result<Vec<String>> {
        let term = key(text)
            .split(space)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if limit == 0
            || !(2..=64).contains(&term.chars().count())
            || !term
                .chars()
                .all(|c| letter(c) || matches!(c, ' ' | '\'' | '-'))
        {
            return Ok(vec![]);
        }
        let fold = folded(&term);
        let primary = primary.map(key);
        let mut found = IndexMap::new();
        let mut add = |word: String, priority: u8| {
            let normalized = key(&word);
            if normalized != term && primary.as_ref() != Some(&normalized) {
                found.entry(word).or_insert(priority);
            }
        };
        for word in
            alternatives
                .into_iter()
                .chain(dictionary.headwords(Key::Folded, &fold, false)?)
        {
            add(word, 0);
        }
        for (index, prefix, priority) in [(Key::Exact, &term, 1), (Key::Folded, &fold, 2)] {
            for word in dictionary.headwords(index, prefix, true)? {
                add(word, priority);
            }
            if term.contains(' ') {
                for target in dictionary.phrase_aliases(index, prefix)? {
                    for word in dictionary.headwords(Key::Exact, &target, false)? {
                        add(word, priority);
                    }
                }
            }
        }
        if let Some(phrases) = primary.as_ref().and_then(|word| self.phrases.get(word)) {
            for phrase in phrases.iter().take(CANDIDATES as usize) {
                for word in dictionary.headwords(Key::Exact, phrase, false)? {
                    add(word, 1);
                }
            }
        }
        if primary.is_none() && found.len() < limit && spelling_word(&fold) {
            let mut corrections = self.spellings(&fold, 1);
            for word in dictionary.spelling_suggestions(&term)? {
                if !corrections.contains(&word) {
                    corrections.push(word);
                }
            }
            add_corrections(dictionary, &mut found, corrections, 3)?;
            if found.is_empty() && fold.chars().count() >= 6 {
                for word in inflected_corrections(dictionary, &fold)? {
                    found.insert(word, 3);
                }
                if found.is_empty() {
                    add_corrections(dictionary, &mut found, self.spellings(&fold, 2), 4)?;
                }
            }
        }
        let mut ranked = Vec::with_capacity(found.len());
        for (word, priority) in found {
            ranked.push((
                priority,
                dictionary.frequency(&word)?,
                dictionary.probability(&word),
                word,
            ));
        }
        ranked.sort_by(
            |(priority, rank, probability, word),
             (next, next_rank, next_probability, next_word)| {
                priority
                    .cmp(next)
                    .then_with(|| rank.total_cmp(next_rank))
                    .then_with(|| next_probability.total_cmp(probability))
                    .then_with(|| word.chars().count().cmp(&next_word.chars().count()))
                    .then_with(|| word.cmp(next_word))
            },
        );
        Ok(ranked
            .into_iter()
            .take(limit)
            .map(|(_, _, _, word)| word)
            .collect())
    }

    fn spellings(&self, word: &str, distance: usize) -> Vec<String> {
        self.spelling
            .lookup(
                word,
                Verbosity::All,
                distance,
                &None,
                Some(CANDIDATES as usize),
                false,
            )
            .into_iter()
            .filter(|candidate| candidate.distance == distance)
            .map(|candidate| candidate.term)
            .collect()
    }
}

fn inflected_corrections(dictionary: &impl Dictionary, word: &str) -> Result<BTreeSet<String>> {
    let variants = edit_variants(&word.chars().collect::<Vec<_>>(), true);
    let mut forms = BTreeSet::new();
    for batch in variants.chunks(400) {
        for (spelling, target) in dictionary.inflected_forms(batch)? {
            if !forms.contains(&spelling)
                && !dictionary.headwords(Key::Exact, &target, false)?.is_empty()
            {
                forms.insert(spelling);
            }
        }
        if forms.len() >= CANDIDATES as usize {
            break;
        }
    }
    Ok(forms)
}

fn add_corrections(
    dictionary: &impl Dictionary,
    found: &mut IndexMap<String, u8>,
    corrections: Vec<String>,
    priority: u8,
) -> Result<()> {
    for word in corrections.into_iter().take(CANDIDATES as usize) {
        let heads = dictionary.headwords(Key::Folded, &folded(&word), false)?;
        if heads.is_empty() {
            if dictionary.resolves_inflection(&word)? {
                found.entry(word).or_insert(priority);
            }
        } else {
            for head in heads {
                found.entry(head).or_insert(priority);
            }
        }
    }
    Ok(())
}
