use crate::{
    forms,
    inventory::Library,
    lookup::{edit_variants, folded, key, Entry},
    turkish, Result,
};
use indexmap::{IndexMap, IndexSet};
use rusqlite::params;
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
};
use symspell_rs::{SymSpell, Verbosity};

const LIMIT: usize = 5;
const CANDIDATES: i64 = 64;

pub(crate) struct TurkishSuggestions {
    packs: BTreeSet<PathBuf>,
    spelling: SymSpell,
    phrases: HashMap<String, Vec<String>>,
}

fn spelling_word(s: &str) -> bool {
    (3..=40).contains(&s.chars().count()) && s.chars().all(crate::language::letter)
}

impl TurkishSuggestions {
    pub(crate) fn prepare(library: &Library, previous: Option<&Self>) -> Result<Option<Self>> {
        let packs: BTreeSet<_> = library
            .packs
            .iter()
            .filter(|pack| pack.value("language") == "tr")
            .map(|pack| pack.path.clone())
            .collect();
        if previous.is_some_and(|prepared| prepared.packs == packs) {
            return Ok(None);
        }
        let mut spelling = SymSpell::new(2, None, 7, 1);
        let mut phrases: HashMap<String, Vec<String>> = HashMap::new();
        let mut words = BTreeSet::new();
        for (pack, db) in library.packs.iter().zip(&library.databases) {
            if !packs.contains(&pack.path) {
                continue;
            }
            let mut query = db.prepare("SELECT DISTINCT key FROM terms WHERE key > ''")?;
            for row in query.query_map([], |row| row.get::<_, String>(0))? {
                words.insert(row?);
            }
        }
        for word in words {
            if spelling_word(&word) {
                spelling.create_dictionary_entry(folded(&word), 1);
            } else if word.contains(' ') {
                for token in forms::words(&word).collect::<BTreeSet<_>>() {
                    if token.chars().count() >= 2 {
                        phrases.entry(token.into()).or_default().push(word.clone());
                    }
                }
            }
        }
        for entries in phrases.values_mut() {
            entries.sort_by_key(|word| word.chars().count());
        }
        Ok(Some(Self {
            packs,
            spelling,
            phrases,
        }))
    }

    pub(crate) fn find(
        &self,
        library: &Library,
        analyzer: Option<&turkish::Analyzer>,
        text: &str,
        entries: &[Entry],
    ) -> Result<Vec<String>> {
        let term = key(text, "tr")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !(2..=64).contains(&term.chars().count())
            || !term
                .chars()
                .all(|c| crate::language::letter(c) || matches!(c, ' ' | '\'' | '-'))
        {
            return Ok(vec![]);
        }
        let fold = folded(&term);
        let packs = library.active("tr", None);
        let primary = entries.first().map(|entry| key(&entry.term, "tr"));
        let mut found = IndexMap::new();
        let mut add = |word: String, priority: u8| {
            let normalized = key(&word, "tr");
            if normalized != term && primary.as_ref() != Some(&normalized) {
                found.entry(word).or_insert(priority);
            }
        };
        for entry in entries.iter().filter(|entry| entry.language == "tr") {
            add(entry.term.clone(), 0);
        }
        for (column, prefix, priority) in [("key", &term, 1), ("folded", &fold, 2)] {
            let end = format!("{prefix}\u{10ffff}");
            for &i in &packs {
                let db = &library.databases[i];
                let mut query = db.prepare_cached(&format!(
                    "SELECT DISTINCT term, {column} FROM terms
                     WHERE {column} >= ?1 AND {column} < ?2 ORDER BY {column}, term LIMIT ?3"
                ))?;
                let mut rows = query.query(params![prefix, end, CANDIDATES])?;
                while let Some(row) = rows.next()? {
                    add(row.get(0)?, priority);
                }
                if term.contains(' ') {
                    let mut query = db.prepare_cached(&format!(
                        "SELECT target FROM forms WHERE {column} >= ?1 AND {column} < ?2
                         ORDER BY {column} LIMIT ?3"
                    ))?;
                    let targets = query
                        .query_map(params![prefix, end, CANDIDATES], |row| {
                            row.get::<_, String>(0)
                        })?
                        .collect::<rusqlite::Result<IndexSet<_>>>()?;
                    for target in targets {
                        for headword in headwords(library, &packs, "key", &target)? {
                            add(headword, priority);
                        }
                    }
                }
            }
        }
        if let Some(phrases) = primary.as_ref().and_then(|word| self.phrases.get(word)) {
            for phrase in phrases.iter().take(CANDIDATES as usize) {
                for headword in headwords(library, &packs, "key", phrase)? {
                    add(headword, 1);
                }
            }
        }
        if entries.is_empty() && found.len() < LIMIT && spelling_word(&fold) {
            let mut corrections = spellings(&self.spelling, &fold, 1);
            if let Some(analyzer) = analyzer {
                for word in analyzer.spelling_suggestions(&term)? {
                    if !corrections.contains(&word) {
                        corrections.push(word);
                    }
                }
            }
            add_corrections(library, analyzer, &packs, &mut found, corrections, 3)?;
            if found.is_empty() && fold.chars().count() >= 6 {
                for word in inflected_corrections(library, &packs, &fold)? {
                    found.insert(word, 3);
                }
                if found.is_empty() {
                    add_corrections(
                        library,
                        analyzer,
                        &packs,
                        &mut found,
                        spellings(&self.spelling, &fold, 2),
                        4,
                    )?;
                }
            }
        }
        let mut ranked = Vec::with_capacity(found.len());
        for (word, priority) in found {
            let frequency = frequency(library, &packs, &word)?;
            let probability = analyzer.map_or(0.0, |analyzer| analyzer.word_probability(&word));
            ranked.push((priority, frequency, probability, word));
        }
        ranked.sort_by(
            |(priority, rank, probability, word),
             (other_priority, other_rank, other_probability, other_word)| {
                priority
                    .cmp(other_priority)
                    .then_with(|| rank.total_cmp(other_rank))
                    .then_with(|| other_probability.total_cmp(probability))
                    .then_with(|| word.chars().count().cmp(&other_word.chars().count()))
                    .then_with(|| word.cmp(other_word))
            },
        );
        Ok(ranked
            .into_iter()
            .take(LIMIT)
            .map(|(_, _, _, word)| word)
            .collect())
    }
}

fn inflected_corrections(
    library: &Library,
    packs: &[usize],
    word: &str,
) -> Result<IndexSet<String>> {
    let variants = edit_variants(&word.chars().collect::<Vec<_>>(), true);
    let mut forms = IndexSet::new();
    for batch in variants.chunks(400) {
        let params = std::iter::repeat_n("?", batch.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT DISTINCT key, target FROM forms WHERE folded IN ({params})
                           ORDER BY key, target LIMIT {CANDIDATES}"
        );
        for &i in packs {
            let mut query = library.databases[i].prepare_cached(&sql)?;
            let rows = query.query_map(rusqlite::params_from_iter(batch), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (spelling, target) = row?;
                if !forms.contains(&spelling)
                    && !headwords(library, packs, "key", &target)?.is_empty()
                {
                    forms.insert(spelling);
                }
            }
        }
        if forms.len() >= CANDIDATES as usize {
            break;
        }
    }
    Ok(forms)
}

fn spellings(index: &SymSpell, word: &str, distance: usize) -> Vec<String> {
    index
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

fn add_corrections(
    library: &Library,
    analyzer: Option<&turkish::Analyzer>,
    packs: &[usize],
    found: &mut IndexMap<String, u8>,
    corrections: Vec<String>,
    priority: u8,
) -> Result<()> {
    for word in corrections.into_iter().take(CANDIDATES as usize) {
        let heads = headwords(library, packs, "folded", &folded(&word))?;
        if !heads.is_empty() {
            for head in heads {
                found.entry(head).or_insert(priority);
            }
        } else if let Some(analyzer) = analyzer {
            if !analyzer.resolve(library, &word, None)?.0.is_empty() {
                found.entry(word).or_insert(priority);
            }
        }
    }
    Ok(())
}

fn headwords(library: &Library, packs: &[usize], column: &str, term: &str) -> Result<Vec<String>> {
    let sql = format!("SELECT DISTINCT term FROM terms WHERE {column} = ?1 ORDER BY term LIMIT ?2");
    let mut found = Vec::new();
    for &i in packs {
        let mut query = library.databases[i].prepare_cached(&sql)?;
        for row in query.query_map(params![term, CANDIDATES], |row| row.get(0))? {
            found.push(row?);
        }
    }
    Ok(found)
}

fn frequency(library: &Library, packs: &[usize], word: &str) -> Result<f64> {
    let key = key(word, "tr");
    let mut rank = f64::INFINITY;
    for &i in packs {
        let pack = &library.packs[i];
        if pack.value("frequencies").parse::<u64>().unwrap_or(0) == 0
            || !matches!(pack.value("frequency_mode"), "rank-based" | "")
        {
            continue;
        }
        let candidate: Option<f64> = library.databases[i]
            .prepare_cached("SELECT min(rank) FROM frequencies WHERE key = ? AND rank > 0")?
            .query_row([&key], |row| row.get(0))?;
        rank = rank.min(candidate.unwrap_or(f64::INFINITY));
    }
    Ok(rank)
}
