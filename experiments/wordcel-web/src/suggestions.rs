use crate::{inventory::Library, lookup::Entry, turkish, Result};
use indexmap::IndexSet;
use rusqlite::params;
use std::{collections::BTreeSet, path::PathBuf};
use turkish_search::{
    folded, inflected_headwords, key, prefix_end, Dictionary, Key, Suggestions, CANDIDATES,
};

pub(crate) struct TurkishSuggestions {
    packs: BTreeSet<PathBuf>,
    index: Suggestions,
    related: Option<serde_json::Value>,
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
        let related_hash: Option<String> = library.reverse_turkish.as_ref().and_then(|db| db.query_row(
            "SELECT value FROM metadata WHERE key='enhanced_sha256'", [], |row| row.get(0)
        ).ok());
        let related = library.packs.iter().find(|pack| pack.enabled && related_hash.as_deref() == Some(pack.value("sha256")))
            .and_then(|pack| pack.path.parent())
            .and_then(|directory| std::fs::read(directory.join("turkdict-related.json")).ok())
            .and_then(|data| serde_json::from_slice(&data).ok());
        Ok(Some(Self {
            packs,
            index: Suggestions::new(words),
            related,
        }))
    }

    /// Prefer a much more common spelling when an unlikely input only matched a form.
    pub(crate) fn corrections(
        &self,
        library: &Library,
        analyzer: &turkish::Analyzer,
        text: &str,
        entries: &[Entry],
    ) -> Result<(bool, Vec<String>)> {
        if text.chars().count() < 4
            || text.chars().any(|c| !c.is_alphabetic())
            || entries.is_empty()
            || entries.iter().any(|entry| entry.route == "exact")
        {
            return Ok((false, vec![]));
        }
        let typed = key(text);
        let probability = analyzer.word_probability(&typed);
        if probability > -6.2 {
            return Ok((false, vec![]));
        }
        let dictionary = DesktopDictionary {
            library,
            packs: library.active("tr", None),
            analyzer: Some(analyzer),
        };
        let fold = folded(&typed);
        let relaxed = entries.iter().any(|entry| entry.route.contains("spelling"));
        let mut candidates = analyzer
            .spelling_suggestions(&typed)?
            .into_iter()
            .map(|word| (analyzer.word_probability(&word), word))
            .collect::<Vec<_>>();
        if relaxed
            && candidates
                .iter()
                .any(|(chance, word)| *chance > -6.2 && folded(word) == fold)
        {
            return Ok((false, vec![]));
        }
        candidates.retain(|(chance, word)| {
            *chance >= probability + 2.0 && key(word) == *word && folded(word) != fold
        });
        candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
        let rare = entries
            .iter()
            .all(|entry| analyzer.word_probability(&key(&entry.term)) < -5.5);
        let mut confident = false;
        let mut words = Vec::new();
        for (_, word) in candidates {
            let mut heads = dictionary.headwords(Key::Exact, &word, false)?;
            if heads.is_empty() {
                heads = inflected_headwords(&dictionary, &word)?;
                heads.truncate(1);
            }
            let candidate = folded(&word);
            let (short, long) = if fold.len() < candidate.len() {
                (&fold, &candidate)
            } else {
                (&candidate, &fold)
            };
            let bytes = long.as_bytes();
            let doubled = short.len() + 1 == long.len()
                && (1..bytes.len()).any(|i| {
                    bytes[i] == bytes[i - 1]
                        && [&bytes[..i], &bytes[i + 1..]].concat() == short.as_bytes()
                });
            for head in heads {
                if !entries.iter().any(|entry| key(&entry.term) == key(&head))
                    && !words.contains(&head)
                    && words.len() < 3
                {
                    confident |= relaxed && rare || doubled;
                    words.push(head);
                }
            }
        }
        Ok((confident, words))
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
        let mut found = self.related_entries(library, primary)?;
        found.extend(self.index.find(&dictionary, text, primary, alternatives, completions, limit)?);
        Ok(found.into_iter().take(limit).collect())
    }
    pub(crate) fn related_entries(
        &self,
        library: &Library,
        primary: Option<&str>,
    ) -> Result<IndexSet<String>> {
        let mut found = IndexSet::new();
        let Some((primary, group)) = primary.and_then(|word| {
            self.related.as_ref()?.get(word).map(|group| (word, group))
        }) else {
            return Ok(found);
        };
        let dictionary = DesktopDictionary {
            library,
            packs: library.active("tr", None),
            analyzer: None,
        };
        for field in ["cross_references", "fixed_expressions", "derived_words"] {
            for word in group[field].as_array().into_iter().flatten().filter_map(|v| v.as_str()) {
                if word != primary && !dictionary.headwords(Key::Exact, &key(word), false)?.is_empty() {
                    found.insert(word.to_owned());
                }
            }
        }
        Ok(found)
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
        self.analyzer.map_or_else(
            || Ok(vec![]),
            |analyzer| analyzer.negative_infinitives(word),
        )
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
