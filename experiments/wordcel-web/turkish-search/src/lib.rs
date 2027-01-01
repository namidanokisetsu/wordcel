use indexmap::IndexMap;
use std::collections::{BTreeSet, HashMap};
use symspell_rs::{SymSpell, Verbosity};
use unicode_general_category::{get_general_category, GeneralCategory};
use unicode_normalization::{char::canonical_combining_class, UnicodeNormalization};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const CANDIDATES: i64 = 64;
const CORRECTIONS: usize = 5;
const COMBINATIONS: usize = 24;
/// How many words can sit between the parts of a phrase, and in a query that is searched for them.
const GAP: usize = 3;
const MAX_GAPPED: usize = 8;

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
    /// The word with every other owner, so "aklıma" gives "aklına", "aklınıza" and so on.
    fn other_owners(&self, word: &str) -> Result<Vec<String>>;
    /// The infinitive of a negative verb: "girmedi" gives "girmemek" and "alamıyor" "alamamak".
    fn negative_infinitives(&self, word: &str) -> Result<Vec<String>>;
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

/// Drops punctuation, so "anlarsın ya" and "Anlarsın ya!" compare equal.
fn searchable(key: &str) -> String {
    let quoted = key.starts_with('\'');
    key.chars()
        .filter(|&c| !is_mark(c))
        .map(|c| {
            if letter(c) || c.is_numeric() || matches!(c, '\'' | '-') {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split(' ')
        .map(|word| if quoted { word.trim_matches('\'') } else { word })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// "gözden (veya gözünden) düşmek" is also looked up as "gözden düşmek".
fn without_parentheses(text: &str) -> String {
    let mut depth = 0;
    text.chars()
        .filter(|c| {
            match c {
                '(' => depth += 1,
                ')' if depth > 0 => {
                    depth -= 1;
                    return false;
                }
                _ => {}
            }
            depth == 0
        })
        .collect()
}

/// Every way to read a headword with alternatives: "kafa (veya kafasını) karıştırmak" is
/// "kafa karıştırmak" and "kafasını karıştırmak". An alternative takes the place of the words
/// before it, at most as many as it has itself.
fn alternatives(text: &str) -> Vec<String> {
    let mut readings = vec![without_parentheses(text)];
    for (open, _) in text.match_indices("(veya ") {
        let Some(length) = text[open..].find(')') else {
            break;
        };
        let before = without_parentheses(&text[..open]);
        let before: Vec<_> = before.split_whitespace().collect();
        let after = without_parentheses(&text[open + length + 1..]);
        for choice in text[open + "(veya ".len()..open + length].split(" veya ") {
            for replaced in 1..=choice.split_whitespace().count().min(before.len()) {
                let start = before[..before.len() - replaced].join(" ");
                readings.push(format!("{start} {choice} {after}"));
            }
        }
    }
    readings
}

/// Only verb phrases do. "bir olmak" and "iyi olmak" would match too many ordinary sentences.
fn takes_words_between(head: &str) -> bool {
    let head = key(&without_parentheses(head));
    (head.ends_with("mak") || head.ends_with("mek"))
        && !head.starts_with("bir ")
        && !head.ends_with(" olmak")
}

fn is_mark(c: char) -> bool {
    use GeneralCategory::*;
    matches!(
        get_general_category(c),
        NonspacingMark | SpacingMark | EnclosingMark
    )
}

struct Phrase {
    word: String,
    folded: String,
    letters: u32,
}

/// One bit per letter, to skip most phrases before measuring the edit distance.
fn letters(folded: &str) -> u32 {
    folded.bytes().fold(0, |set, b| match b {
        b'a'..=b'z' => set | 1 << (b - b'a'),
        _ => set,
    })
}

/// Edit distance with swaps to the start of `text`, or None above `max`.
fn distance(query: &[u8], text: &[u8], max: usize) -> Option<usize> {
    if text.len() + max < query.len() {
        return None;
    }
    let text = &text[..text.len().min(query.len() + max)];
    let mut before = vec![0; text.len() + 1];
    let mut last: Vec<usize> = (0..=text.len()).collect();
    let mut row = vec![0; text.len() + 1];
    for i in 1..=query.len() {
        row[0] = i;
        let mut best = i;
        for j in 1..=text.len() {
            let mut cost = (last[j - 1] + usize::from(query[i - 1] != text[j - 1]))
                .min(last[j] + 1)
                .min(row[j - 1] + 1);
            if i > 1 && j > 1 && query[i - 1] == text[j - 2] && query[i - 2] == text[j - 1] {
                cost = cost.min(before[j - 2] + 1);
            }
            row[j] = cost;
            best = best.min(cost);
        }
        if best > max {
            return None;
        }
        std::mem::swap(&mut before, &mut last);
        std::mem::swap(&mut last, &mut row);
    }
    last.into_iter().min().filter(|&distance| distance <= max)
}

#[derive(Clone, Copy)]
enum Match {
    /// The same letters with the spaces left out, as in "herşey".
    Joined,
    /// A phrase that may still be typed, with at most this many typos.
    Typed(usize),
}

/// Priority, then the order inside it.
type Rank = (u8, usize);

/// A word of the query, or what the spelling engine thinks was meant.
struct Token {
    spellings: Vec<Spelling>,
    known: bool,
}

struct Spelling {
    text: String,
    lemmas: Vec<String>,
}

pub struct Suggestions {
    spelling: SymSpell,
    phrases: HashMap<String, Vec<String>>,
    all_phrases: Vec<Phrase>,
}

impl Suggestions {
    pub fn new(words: impl IntoIterator<Item = String>) -> Self {
        let mut spelling = SymSpell::new(2, None, 7, 1);
        let mut phrases: HashMap<String, Vec<String>> = HashMap::new();
        let mut all_phrases = Vec::new();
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
                let full = searchable(&folded(&word));
                let mut spellings = BTreeSet::from([full]);
                spellings.extend(alternatives(&word).iter().map(|text| searchable(&folded(text))));
                for folded in spellings.iter().filter(|text| text.contains(' ')) {
                    all_phrases.push(Phrase {
                        letters: letters(folded),
                        folded: folded.clone(),
                        word: word.clone(),
                    });
                }
            }
        }
        for entries in phrases.values_mut() {
            entries.sort_by_key(|word| word.chars().count());
        }
        all_phrases.sort_by(|a: &Phrase, b| a.folded.cmp(&b.folded));
        Self {
            spelling,
            phrases,
            all_phrases,
        }
    }

    /// With `completions`, the results include every headword that starts with `text`.
    /// Without it, those that only share their first letters with `primary` are left out.
    pub fn find(
        &self,
        dictionary: &impl Dictionary,
        text: &str,
        primary: Option<&str>,
        alternatives: impl IntoIterator<Item = String>,
        completions: bool,
        limit: usize,
    ) -> Result<Vec<String>> {
        let typed = key(text)
            .split(space)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let term = searchable(&typed);
        let max_len = if term.contains(' ') { 600 } else { 64 };
        if limit == 0 || !(2..=max_len).contains(&term.chars().count()) {
            return Ok(vec![]);
        }
        let fold = folded(&term);
        let primary = primary.map(key);
        let mut found = IndexMap::new();
        let mut add = |word: String, priority: u8| {
            let normalized = key(&word);
            if normalized != typed && primary.as_ref() != Some(&normalized) {
                found.entry(word).or_insert((priority, 0));
            }
        };
        for word in
            alternatives
                .into_iter()
                .chain(dictionary.headwords(Key::Folded, &fold, false)?)
        {
            add(word, 0);
        }
        let related_only = primary.as_ref().filter(|_| !completions);
        if let Some(primary) = &primary {
            for word in derived_headwords(dictionary, primary)? {
                add(word, 1);
            }
        }
        for (index, prefix, priority) in [(Key::Exact, &term, 1), (Key::Folded, &fold, 2)] {
            if related_only.is_some() {
                break;
            }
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
            // Common verbs have over a thousand phrases, so rank them before the cut.
            // The list is already sorted by length, which decides between equals.
            let mut ranked = phrases
                .iter()
                .map(|phrase| Ok((dictionary.frequency(phrase)?, dictionary.probability(phrase), phrase)))
                .collect::<Result<Vec<_>>>()?;
            ranked.sort_by(|(rank, probability, _), (next, next_probability, _)| {
                rank.total_cmp(next)
                    .then_with(|| next_probability.total_cmp(probability))
            });
            for (_, _, phrase) in ranked.into_iter().take(CANDIDATES as usize) {
                for word in dictionary.headwords(Key::Exact, phrase, false)? {
                    add(word, 1);
                }
            }
        }
        // Try spelling recovery when direct candidates are sparse, even if all ranked results are shown.
        if primary.is_none() && found.len() < limit.min(5) && spelling_word(&fold) {
            let mut corrections = self.spellings(&fold, 1);
            for word in dictionary.spelling_suggestions(&term)? {
                if !corrections.contains(&word) {
                    corrections.push(word);
                }
            }
            add_corrections(dictionary, &mut found, corrections, 4)?;
            if found.is_empty() && fold.chars().count() >= 6 {
                for word in inflected_corrections(dictionary, &fold)? {
                    found.insert(word, (4, 0));
                }
                if found.is_empty() {
                    add_corrections(dictionary, &mut found, self.spellings(&fold, 2), 5)?;
                }
            }
        }
        if primary.is_none() && found.len() < limit.min(5) {
            if !term.contains(' ') {
                self.add_phrases(dictionary, &mut found, &fold, Match::Joined, 3)?;
                let joined = found.values().any(|&(priority, _)| priority <= 3);
                if !joined && !dictionary.resolves_inflection(&term)? {
                    for (order, word) in split_word(dictionary, &term)?.into_iter().enumerate() {
                        found.shift_remove(&word);
                        found.insert(word, (3, order));
                    }
                }
            } else {
                for word in self.phrase_headwords(dictionary, &fold, true)? {
                    found.entry(word).or_insert((3, 0));
                }
                if found.is_empty() {
                    self.recover_phrase(dictionary, &mut found, &term, &fold)?;
                }
            }
        }
        found.retain(|word, _| key(word) != typed);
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

    /// The phrases that `text` is a form of, whoever it is about: "aklıma geldi" and
    /// "aklımıza gelir" are both "aklına gelmek".
    pub fn phrase_entries(&self, dictionary: &impl Dictionary, text: &str) -> Result<Vec<String>> {
        let term = searchable(&key(text));
        if !term.contains(' ') || term.chars().count() > 64 {
            return Ok(vec![]);
        }
        let tokens = term
            .split(' ')
            .map(|word| {
                let mut texts = vec![word.to_owned()];
                texts.extend(dictionary.other_owners(word)?);
                Ok(Token {
                    spellings: read_spellings(dictionary, texts)?,
                    known: true,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let all: Vec<_> = tokens.iter().collect();
        let heads = self.corrected_headwords(dictionary, &all, false)?;
        if !heads.is_empty() {
            return Ok(heads);
        }
        Ok(self.gapped_headwords(dictionary, &all)?.map_or(vec![], |(_, heads)| heads))
    }

    /// Verb phrases with up to `GAP` other words between their parts, so "aklıma hiç gelmedi" is
    /// "aklına gelmek". The first and last words have to belong to the phrase. Also gives the
    /// positions of the words that do.
    fn gapped_headwords(
        &self,
        dictionary: &impl Dictionary,
        tokens: &[&Token],
    ) -> Result<Option<(Vec<usize>, Vec<String>)>> {
        let count = tokens.len();
        if !(3..=MAX_GAPPED).contains(&count) {
            return Ok(None);
        }
        // Leave out as few words as possible.
        for skipped in 1..=GAP.min(count - 2) {
            for set in 0..1usize << (count - 2) {
                if set.count_ones() as usize != skipped {
                    continue;
                }
                let kept: Vec<_> = (0..count)
                    .filter(|&i| i == 0 || i == count - 1 || set & 1 << (i - 1) == 0)
                    .collect();
                let words: Vec<_> = kept.iter().map(|&i| tokens[i]).collect();
                let mut heads = self.corrected_headwords(dictionary, &words, false)?;
                heads.retain(|head| takes_words_between(head));
                if !heads.is_empty() {
                    return Ok(Some((kept, heads)));
                }
            }
        }
        Ok(None)
    }

    /// Finds phrases that differ from `fold` only by typos, spacing or punctuation.
    fn similar(&self, fold: &str, kind: Match) -> Vec<(usize, &str)> {
        let length = fold.len();
        let max = match kind {
            Match::Joined => 0,
            Match::Typed(most) => most.min(match length {
                0..=4 => 0,
                5..=7 => 1,
                _ => 2,
            }),
        };
        let set = letters(fold);
        let mut matches: Vec<_> = self
            .all_phrases
            .iter()
            .filter(|phrase| (set & !phrase.letters).count_ones() as usize <= max)
            .filter_map(|phrase| {
                let edits = if matches!(kind, Match::Joined) {
                    fold.bytes()
                        .eq(phrase.folded.bytes().filter(|&b| b != b' '))
                        .then_some(0)
                } else {
                    distance(
                        fold.as_bytes(),
                        phrase.folded.as_bytes(),
                        max,
                    )
                };
                edits.map(|edits| (edits, phrase.word.as_str()))
            })
            .collect();
        matches.sort_by_key(|(edits, word)| (*edits, word.len()));
        matches.truncate(CANDIDATES as usize);
        matches
    }

    fn add_phrases(
        &self,
        dictionary: &impl Dictionary,
        found: &mut IndexMap<String, Rank>,
        fold: &str,
        kind: Match,
        priority: u8,
    ) -> Result<()> {
        for (edits, phrase) in self.similar(fold, kind) {
            for word in dictionary.headwords(Key::Exact, phrase, false)? {
                found.entry(word).or_insert((priority, edits));
            }
        }
        Ok(())
    }

    /// Phrases spelled like `fold`, ignoring punctuation and optional parts.
    fn phrase_headwords(
        &self,
        dictionary: &impl Dictionary,
        fold: &str,
        prefix: bool,
    ) -> Result<Vec<String>> {
        let start = self
            .all_phrases
            .partition_point(|phrase| phrase.folded.as_str() < fold);
        let mut heads = Vec::new();
        for phrase in self.all_phrases[start..]
            .iter()
            .take_while(|phrase| {
                if prefix {
                    phrase.folded.starts_with(fold)
                } else {
                    phrase.folded == fold
                }
            })
            .take(CANDIDATES as usize)
        {
            heads.extend(dictionary.headwords(Key::Exact, &phrase.word, false)?);
        }
        // The plain phrase goes before the same one with optional parts.
        heads.sort_by_key(|head| head.chars().count());
        Ok(heads)
    }

    /// Corrects each unknown word with the spelling engine and looks the phrase up again.
    /// Letter distance is only for what the engine cannot correct.
    fn recover_phrase(
        &self,
        dictionary: &impl Dictionary,
        found: &mut IndexMap<String, Rank>,
        term: &str,
        fold: &str,
    ) -> Result<()> {
        let tokens = term
            .split(' ')
            .map(|word| read_token(dictionary, word))
            .collect::<Result<Vec<_>>>()?;
        if tokens.len() <= 6 {
            for (order, head) in self
                .corrected_headwords(dictionary, &tokens.iter().collect::<Vec<_>>(), true)?
                .into_iter()
                .enumerate()
            {
                found.entry(head).or_insert((4, order));
            }
            if !found.is_empty() {
                return Ok(());
            }
        }
        // A near phrase is only a guess when every word is already spelled correctly.
        let known = tokens.iter().all(|token| token.known);
        let short_phrase = fold.chars().count() <= 64;
        if short_phrase {
            self.add_phrases(
                dictionary,
                found,
                fold,
                Match::Typed(1),
                if known { 6 } else { 4 },
            )?;
        }
        if known || found.is_empty() {
            self.add_contained(dictionary, found, &tokens)?;
        }
        if short_phrase && !known && !found.values().any(|&(priority, _)| priority == 4) {
            self.add_phrases(dictionary, found, fold, Match::Typed(2), 6)?;
        }
        Ok(())
    }

    /// Splits a longer query into the headwords it contains, longest first.
    fn add_contained(
        &self,
        dictionary: &impl Dictionary,
        found: &mut IndexMap<String, Rank>,
        tokens: &[Token],
    ) -> Result<()> {
        let words: Vec<_> = tokens.iter().collect();
        let mut used = vec![false; tokens.len()];
        for size in (1..=tokens.len().min(6)).rev() {
            // Look for separated phrases once every phrase in one piece is found.
            if size == 1 {
                self.add_gapped(dictionary, found, &words, &mut used)?;
            }
            for start in 0..=tokens.len() - size {
                let range = start..start + size;
                if used[range.clone()].contains(&true) {
                    continue;
                }
                let heads = if size == 1 {
                    word_headwords(dictionary, &tokens[start])?
                } else {
                    self.corrected_headwords(dictionary, &words[range.clone()], false)?
                };
                if heads.is_empty() {
                    continue;
                }
                used[range].fill(true);
                for (order, head) in heads.into_iter().enumerate() {
                    found.entry(head).or_insert(if size > 1 {
                        (5, start * CANDIDATES as usize + order)
                    } else {
                        (7, start)
                    });
                }
            }
        }
        Ok(())
    }

    fn add_gapped(
        &self,
        dictionary: &impl Dictionary,
        found: &mut IndexMap<String, Rank>,
        words: &[&Token],
        used: &mut [bool],
    ) -> Result<()> {
        for size in 3..=words.len().min(MAX_GAPPED) {
            for start in 0..=words.len() - size {
                if used[start] || used[start + size - 1] {
                    continue;
                }
                let range = start..start + size;
                let Some((kept, heads)) = self.gapped_headwords(dictionary, &words[range])? else {
                    continue;
                };
                if kept.iter().any(|i| used[start + i]) {
                    continue;
                }
                for i in kept {
                    used[start + i] = true;
                }
                for (order, head) in heads.into_iter().enumerate() {
                    found.entry(head).or_insert((5, start * CANDIDATES as usize + order));
                }
            }
        }
        Ok(())
    }

    /// Phrases made of the likely spellings of `tokens`, in the engine's order.
    fn corrected_headwords(
        &self,
        dictionary: &impl Dictionary,
        tokens: &[&Token],
        prefix: bool,
    ) -> Result<Vec<String>> {
        let mut heads: Vec<String> = Vec::new();
        for (start, last) in combinations(tokens) {
            let text = format!("{start}{}", last.text);
            let mut matches = self.phrase_headwords(dictionary, &folded(&text), prefix)?;
            let mut targets: Vec<String> = if prefix {
                dictionary.phrase_aliases(Key::Folded, &text)?
            } else {
                dictionary
                    .inflected_forms(&[text])?
                    .into_iter()
                    .map(|(_, lemma)| lemma)
                    .collect()
            };
            targets.sort_by_key(|target| target.chars().count());
            for target in targets {
                matches.extend(dictionary.headwords(Key::Exact, &target, false)?);
            }
            // The inflected phrase may be missing from the form list, as with "gözden düştüm".
            for lemma in &last.lemmas {
                let base = folded(&format!("{start}{lemma}"));
                matches.extend(self.phrase_headwords(dictionary, &base, false)?);
            }
            for head in matches {
                if !heads.contains(&head) {
                    heads.push(head);
                }
            }
        }
        Ok(heads)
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

/// "şey" is often joined to the word before it, as in "hiçbirşey".
/// Splitting any other word would hide the right correction for ordinary typos.
fn split_word(dictionary: &impl Dictionary, word: &str) -> Result<Vec<String>> {
    let Some(before) = word.strip_suffix("şey").or(word.strip_suffix("sey")) else {
        return Ok(vec![]);
    };
    if before.chars().count() < 3 {
        return Ok(vec![]);
    }
    let mut heads = dictionary.headwords(Key::Exact, before, false)?;
    if heads.is_empty() {
        heads = dictionary.headwords(Key::Folded, &folded(before), false)?;
    }
    let mut best = None;
    for head in heads {
        let rank = dictionary.frequency(&head)?;
        if best.as_ref().is_none_or(|(lowest, _)| rank < *lowest) {
            best = Some((rank, head));
        }
    }
    let Some((_, first)) = best else {
        return Ok(vec![]);
    };
    let thing = dictionary.headwords(Key::Exact, "şey", false)?;
    Ok(thing
        .into_iter()
        .next()
        .map_or(vec![], |thing| vec![first, thing]))
}

/// Headwords made from `word` with derivational suffixes, such as "gözlükçü" from "göz".
fn derived_headwords(dictionary: &impl Dictionary, word: &str) -> Result<Vec<String>> {
    let mut derived = Vec::new();
    // The letters that the suffixes in `NOUN_SUFFIXES` and `VERB_SUFFIX` start with.
    for letter in ['l', 'c', 'ç', 's', 'd', 't'] {
        for head in dictionary.headwords(Key::Exact, &format!("{word}{letter}"), true)? {
            if key(&head).strip_prefix(word).is_some_and(is_derivation) {
                derived.push(head);
            }
        }
    }
    Ok(derived)
}

/// A capital letter stands for the letters that vowel harmony and assimilation choose from.
const NOUN_SUFFIXES: [&str; 9] = ["lI", "lIk", "sIz", "CI", "CIk", "CA", "CIl", "DAş", "sAl"];
const VERB_SUFFIX: &str = "lA";
const VOICES: [&str; 5] = ["n", "ş", "t", "DIr", "Il"];
const VERB_ENDINGS: [&str; 5] = ["mA", "yIş", "Iş", "yIcI", "IcI"];

fn is_derivation(suffixes: &str) -> bool {
    suffixes.is_empty()
        || NOUN_SUFFIXES
            .iter()
            .any(|suffix| without_suffix(suffixes, suffix).is_some_and(is_derivation))
        || without_suffix(suffixes, VERB_SUFFIX).is_some_and(is_verb_derivation)
}

fn is_verb_derivation(suffixes: &str) -> bool {
    without_suffix(suffixes, "mAk") == Some("")
        || VERB_ENDINGS
            .iter()
            .any(|suffix| without_suffix(suffixes, suffix).is_some_and(is_derivation))
        || VOICES
            .iter()
            .any(|suffix| without_suffix(suffixes, suffix).is_some_and(is_verb_derivation))
}

fn without_suffix<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let mut rest = text.chars();
    for expected in suffix.chars() {
        let letter = rest.next()?;
        let matches = match expected {
            'A' => matches!(letter, 'a' | 'e'),
            'I' => matches!(letter, 'ı' | 'i' | 'u' | 'ü'),
            'C' => matches!(letter, 'c' | 'ç'),
            'D' => matches!(letter, 'd' | 't'),
            _ => letter == expected,
        };
        if !matches {
            return None;
        }
    }
    Some(rest.as_str())
}

/// Keeps the typed word and adds the same word with other owners, or the engine's
/// corrections when nothing knows it.
fn read_token(dictionary: &impl Dictionary, word: &str) -> Result<Token> {
    let known = !spelling_word(word)
        || !dictionary.headwords(Key::Folded, &folded(word), false)?.is_empty()
        || !dictionary.inflected_forms(&[word.to_owned()])?.is_empty()
        || dictionary.resolves_inflection(word)?;
    let mut texts = vec![word.to_owned()];
    if known {
        texts.extend(dictionary.other_owners(word)?);
    } else {
        for text in dictionary.spelling_suggestions(word)? {
            let text = key(&text);
            if texts.len() <= CORRECTIONS && !texts.contains(&text) {
                texts.push(text);
            }
        }
    }
    Ok(Token {
        spellings: read_spellings(dictionary, texts)?,
        known,
    })
}

fn read_spellings(dictionary: &impl Dictionary, texts: Vec<String>) -> Result<Vec<Spelling>> {
    texts
        .into_iter()
        .enumerate()
        .map(|(order, text)| {
            // Some idioms are only negative, such as "gözüne uyku girmemek".
            let mut lemmas = if order == 0 {
                dictionary.negative_infinitives(&text)?
            } else {
                vec![]
            };
            lemmas.extend(
                dictionary
                    .inflected_forms(&[text.clone()])?
                    .into_iter()
                    .map(|(_, lemma)| lemma),
            );
            Ok(Spelling { text, lemmas })
        })
        .collect()
}

/// The most likely ways to spell the words together, best first, with the last word apart.
fn combinations<'a>(tokens: &[&'a Token]) -> Vec<(String, &'a Spelling)> {
    let Some((last, before)) = tokens.split_last() else {
        return vec![];
    };
    let mut starts = vec![(0, String::new())];
    for token in before {
        starts = starts
            .iter()
            .flat_map(|(cost, start)| {
                token
                    .spellings
                    .iter()
                    .enumerate()
                    .map(move |(order, word)| (cost + order, format!("{start}{} ", word.text)))
            })
            .collect();
        starts.sort_by_key(|(cost, _)| *cost);
        starts.truncate(COMBINATIONS);
    }
    let mut all: Vec<_> = starts
        .iter()
        .flat_map(|(cost, start)| {
            last.spellings
                .iter()
                .enumerate()
                .map(move |(order, word)| (cost + order, start.clone(), word))
        })
        .collect();
    all.sort_by_key(|(cost, _, _)| *cost);
    all.truncate(COMBINATIONS);
    all.into_iter()
        .map(|(_, start, word)| (start, word))
        .collect()
}

/// Headwords for one word, from its first spelling that has any.
fn word_headwords(dictionary: &impl Dictionary, token: &Token) -> Result<Vec<String>> {
    for spelling in &token.spellings {
        if spelling.text.chars().count() < 2 {
            continue;
        }
        let mut heads = dictionary.headwords(Key::Exact, &spelling.text, false)?;
        if heads.is_empty() {
            heads = inflected_headwords(dictionary, &spelling.text)?;
        }
        let fold = folded(&spelling.text);
        if heads.is_empty() {
            heads = dictionary.headwords(Key::Folded, &fold, false)?;
        }
        if heads.is_empty() && fold != spelling.text {
            heads = inflected_headwords(dictionary, &fold)?;
        }
        if !heads.is_empty() {
            return Ok(heads);
        }
    }
    Ok(vec![])
}

pub fn inflected_headwords(dictionary: &impl Dictionary, form: &str) -> Result<Vec<String>> {
    let mut heads = Vec::new();
    for (_, lemma) in dictionary.inflected_forms(&[form.to_owned()])? {
        for head in dictionary.headwords(Key::Exact, &lemma, false)? {
            if !heads.contains(&head) {
                heads.push(head);
            }
        }
    }
    Ok(heads)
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
    found: &mut IndexMap<String, Rank>,
    corrections: Vec<String>,
    priority: u8,
) -> Result<()> {
    for word in corrections.into_iter().take(CANDIDATES as usize) {
        let heads = dictionary.headwords(Key::Folded, &folded(&word), false)?;
        if heads.is_empty() {
            if dictionary.resolves_inflection(&word)? {
                found.entry(word).or_insert((priority, 0));
            }
        } else {
            for head in heads {
                found.entry(head).or_insert((priority, 0));
            }
        }
    }
    Ok(())
}
