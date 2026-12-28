use crate::{inventory::Library, lookup::Entry, turkish, Result};
use indexmap::IndexSet;
use rusqlite::params;
use std::{collections::BTreeSet, path::PathBuf};
use turkish_search::{folded, key, prefix_end, Dictionary, Key, Suggestions, CANDIDATES};

pub(crate) struct TurkishSuggestions {
    packs: BTreeSet<PathBuf>,
    index: Suggestions,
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
        let mut words = Vec::new();
        for (pack, db) in library.packs.iter().zip(&library.databases) {
            if packs.contains(&pack.path) {
                let mut query = db.prepare("SELECT DISTINCT key FROM terms WHERE key > ''")?;
                for row in query.query_map([], |row| row.get::<_, String>(0))? {
                    words.push(row?);
                }
            }
        }
        Ok(Some(Self {
            packs,
            index: Suggestions::new(words),
        }))
    }

    pub(crate) fn find(
        &self,
        library: &Library,
        analyzer: Option<&turkish::Analyzer>,
        text: &str,
        entries: &[Entry],
        completions: bool,
        limit: usize,
    ) -> Result<Vec<String>> {
        let dictionary = DesktopDictionary {
            library,
            packs: library.active("tr", None),
            analyzer,
        };
        let primary = entries.first().map(|entry| entry.term.as_str());
        let alternatives = entries
            .iter()
            .filter(|entry| entry.language == "tr")
            .map(|entry| entry.term.clone());
        self.index.find(&dictionary, text, primary, alternatives, completions, limit)
    }
}

struct DesktopDictionary<'a> {
    library: &'a Library,
    packs: Vec<usize>,
    analyzer: Option<&'a turkish::Analyzer>,
}

fn column(index: Key) -> &'static str {
    match index {
        Key::Exact => "key",
        Key::Folded => "folded",
    }
}

impl Dictionary for DesktopDictionary<'_> {
    fn headwords(&self, index: Key, text: &str, prefix: bool) -> Result<Vec<String>> {
        let column = column(index);
        let query = if prefix {
            format!(
                "SELECT DISTINCT term, {column} FROM terms WHERE {column} >= ?1 AND {column} < ?2
                     ORDER BY {column}, term LIMIT ?3"
            )
        } else {
            format!("SELECT DISTINCT term FROM terms WHERE {column} = ?1 ORDER BY term LIMIT ?2")
        };
        let mut entries = Vec::new();
        for &i in &self.packs {
            let mut query = self.library.databases[i].prepare_cached(&query)?;
            let mut rows = if prefix {
                query.query(params![text, prefix_end(text), CANDIDATES])?
            } else {
                query.query(params![text, CANDIDATES])?
            };
            while let Some(row) = rows.next()? {
                entries.push(row.get(0)?);
            }
        }
        Ok(entries)
    }

    fn phrase_aliases(&self, index: Key, prefix: &str) -> Result<Vec<String>> {
        let column = column(index);
        let prefix = &match index {
            Key::Exact => prefix.to_owned(),
            Key::Folded => folded(prefix),
        };
        let sql = format!(
            "SELECT target FROM forms WHERE {column} >= ?1 AND {column} < ?2
                           ORDER BY {column} LIMIT ?3"
        );
        let mut targets = IndexSet::new();
        for &i in &self.packs {
            let mut query = self.library.databases[i].prepare_cached(&sql)?;
            for row in query.query_map(params![prefix, prefix_end(prefix), CANDIDATES], |row| {
                row.get(0)
            })? {
                targets.insert(row?);
            }
        }
        Ok(targets.into_iter().collect())
    }

    /// Accepts forms with or without their Turkish letters.
    fn inflected_forms(&self, forms: &[String]) -> Result<Vec<(String, String)>> {
        let params = (1..=forms.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT DISTINCT key, target FROM forms WHERE folded IN ({params}) OR key IN ({params})
                           ORDER BY key, target LIMIT {CANDIDATES}"
        );
        let mut matches = Vec::new();
        for &i in &self.packs {
            let mut query = self.library.databases[i].prepare_cached(&sql)?;
            for row in query.query_map(rusqlite::params_from_iter(forms), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })? {
                matches.push(row?);
            }
        }
        Ok(matches)
    }

    fn spelling_suggestions(&self, text: &str) -> Result<Vec<String>> {
        self.analyzer.map_or_else(
            || Ok(vec![]),
            |analyzer| analyzer.spelling_suggestions(text),
        )
    }

    fn resolves_inflection(&self, text: &str) -> Result<bool> {
        self.analyzer.map_or_else(
            || Ok(false),
            |analyzer| Ok(!analyzer.resolve(self.library, text, None)?.0.is_empty()),
        )
    }

    fn other_owners(&self, word: &str) -> Result<Vec<String>> {
        self.analyzer
            .map_or_else(|| Ok(vec![]), |analyzer| analyzer.other_owners(word))
    }

    fn negative_infinitives(&self, word: &str) -> Result<Vec<String>> {
        self.analyzer
            .map_or_else(|| Ok(vec![]), |analyzer| analyzer.negative_infinitives(word))
    }

    fn frequency(&self, word: &str) -> Result<f64> {
        let key = key(word);
        let mut rank = f64::INFINITY;
        for &i in &self.packs {
            let pack = &self.library.packs[i];
            if pack.value("frequencies").parse::<u64>().unwrap_or(0) == 0
                || !matches!(pack.value("frequency_mode"), "rank-based" | "")
            {
                continue;
            }
            let candidate: Option<f64> = self.library.databases[i]
                .prepare_cached("SELECT min(rank) FROM frequencies WHERE key = ? AND rank > 0")?
                .query_row([&key], |row| row.get(0))?;
            rank = rank.min(candidate.unwrap_or(f64::INFINITY));
        }
        Ok(rank)
    }

    fn probability(&self, word: &str) -> f64 {
        // The model has no phrases, so a phrase counts as its rarest word. The chance of all
        // its words decides between phrases that share it, as most of those with "etmek" do.
        self.analyzer.map_or(0.0, |analyzer| {
            let words = word.split(' ').map(|word| analyzer.word_probability(word));
            let (rarest, all) = words.fold((f64::INFINITY, 0.0), |(rarest, all), word| {
                (rarest.min(word), all + word)
            });
            rarest + all / 1000.0
        })
    }
}
