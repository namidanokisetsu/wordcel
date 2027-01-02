use crate::{forms, inventory::Library, read_entries, EntryRow, Result, FOLDED};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use turkish_search::edit_variants;
pub use turkish_search::folded;
use unicode_normalization::UnicodeNormalization;

pub fn key(text: &str, language: &str) -> String {
    if language == "tr" {
        return turkish_search::key(text);
    }
    text.nfkc()
        .map(|c| match (language, c) {
            ("ar", 'ک') => 'ك',
            ("ar", 'ی') => 'ي',
            _ => c,
        })
        .collect::<String>()
        .trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .to_lowercase()
}

fn spelling_keys(term: &str, language: &str) -> IndexSet<String> {
    let mut keys = IndexSet::from([term.to_owned()]);
    if language == "ja" {
        for (start, end, offset) in [('ァ', 'ヶ', -0x60), ('ぁ', 'ゖ', 0x60)] {
            keys.insert(
                term.chars()
                    .map(|c| {
                        if (start..=end).contains(&c) {
                            char::from_u32((c as i32 + offset) as u32).unwrap()
                        } else {
                            c
                        }
                    })
                    .collect(),
            );
        }
    }
    keys
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Frequency {
    pub source: String,
    pub rank: Option<f64>,
    pub label: String,
    pub reading: String,
    pub mode: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub id: String,
    pub term: String,
    pub reading: String,
    pub source: String,
    pub language: String,
    pub definitions: Vec<Value>,
    pub rules: Vec<String>,
    pub route: String,
    pub frequencies: Vec<Frequency>,
    pub inflection: Vec<String>,
    pub pitches: Vec<Value>,
    pub morphology: Vec<crate::turkish::Analysis>,
    pub lookup_length: usize,
}

impl Entry {
    pub(crate) fn recovered(mut self) -> Self {
        self.route = if self.route == "form" {
            "form spelling"
        } else {
            "spelling"
        }
        .into();
        self
    }
}

impl Library {
    pub(crate) fn english_completions(&self, prefix: &str, limit: usize) -> Result<Vec<String>> {
        let prefix = key(prefix, "en");
        if prefix.is_empty() || !prefix.bytes().all(|c| c.is_ascii_lowercase()) {
            return Ok(vec![]);
        }
        let mut words = IndexSet::new();
        for i in self.active("en", None) {
            let mut query = self.databases[i].prepare_cached(
                "SELECT DISTINCT term FROM terms WHERE key GLOB ?1 ORDER BY key LIMIT ?2",
            )?;
            let rows = query
                .query_map(rusqlite::params![format!("{prefix}*"), limit as i64], |r| {
                    r.get::<_, String>(0)
                })?;
            for row in rows {
                words.insert(row?);
            }
        }
        let mut words: Vec<_> = words.into_iter().collect();
        words.sort_by_key(|s| (!s.starts_with(&prefix), s.len()));
        words.truncate(limit);
        Ok(words)
    }

    pub fn reverse(
        &self,
        text: &str,
        language: &str,
        limit: usize,
        exact: bool,
    ) -> Result<Vec<Entry>> {
        if language == "tr" {
            if let Some(db) = &self.reverse_turkish {
                let hash: Option<String> = db.query_row(
                    "SELECT value FROM metadata WHERE key='enhanced_sha256'", [], |row| row.get(0)
                ).ok();
                let matching_pack = hash.as_deref().is_some_and(|hash| self.active("tr", None).iter()
                    .any(|&i| self.packs[i].value("sha256") == hash));
                if matching_pack {
                    let query = text.trim().to_lowercase();
                    let query = query.strip_prefix("to ").unwrap_or(&query);
                    let mut statement = db.prepare_cached(
                        "SELECT t.headword FROM query q JOIN hit h ON h.query_id=q.id JOIN target t ON t.id=h.target_id WHERE q.term=? ORDER BY h.position LIMIT ?"
                    )?;
                    let heads = statement.query_map(rusqlite::params![query, limit as i64], |row| row.get::<_, String>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    let mut results = Vec::new();
                    for head in heads {
                        let mut found = self.lookup(&head, "tr", None, Some(60), false)?;
                        found.retain(|entry| key(&entry.term, "tr") == key(&head, "tr"));
                        for entry in &mut found { entry.route = "English gloss".into(); }
                        results.extend(found);
                    }
                    if !results.is_empty() { return Ok(results); }
                }
            }
        }
        let words: Vec<_> = text
            .split(|c| !crate::language::alphanumeric(c))
            .filter(|s| !s.is_empty())
            .take(12)
            .collect();
        if words.is_empty() {
            return Ok(vec![]);
        }
        let query = words
            .iter()
            .map(|w| format!("\"{w}\""))
            .collect::<Vec<_>>()
            .join(" AND ");
        let plain = words.join(" ").to_lowercase();
        let rows = read_entries(
            &self.databases,
            &self.active(language, None),
            &crate::gloss_sql(exact),
            &[&query, &plain, &(limit as i64)],
        )?;
        let mut entries = rows
            .into_iter()
            .take(limit)
            .map(|row| self.entry(row, "English gloss", &[]))
            .collect::<Result<Vec<_>>>()?;
        self.attach_metadata(&mut entries, language)?;
        Ok(entries)
    }

    pub fn suggest(&self, text: &str, language: &str, limit: usize) -> Result<Vec<String>> {
        let word = if language == "tr" {
            folded(text)
        } else {
            key(text, language)
        };
        let chars: Vec<char> = word.chars().collect();
        if !(2..=40).contains(&chars.len()) || !chars.iter().copied().all(crate::language::letter) {
            return Ok(vec![]);
        }
        let variants = edit_variants(&chars, language == "tr");
        let mut found = std::collections::BTreeSet::new();
        for i in self.active(language, None) {
            for batch in variants.chunks(400) {
                let args = vec!["?"; batch.len()].join(",");
                let column = if language == "tr" { "folded" } else { "key" };
                let sql = format!("SELECT term FROM terms WHERE {column} IN ({args}) LIMIT 40");
                let mut stmt = self.databases[i].prepare_cached(&sql)?;
                let rows =
                    stmt.query_map(rusqlite::params_from_iter(batch), |r| r.get::<_, String>(0))?;
                for row in rows {
                    found.insert(row?);
                }
            }
        }
        let mut found: Vec<_> = found.into_iter().collect();
        found.sort_by_key(|s| s.chars().count().abs_diff(chars.len()));
        found.truncate(limit);
        Ok(found)
    }
    pub(crate) fn entry(&self, row: EntryRow, route: &str, labels: &[String]) -> Result<Entry> {
        let pack = &self.packs[row.pack];
        Ok(Entry {
            id: format!(
                "{}:{}",
                pack.path.file_stem().unwrap_or_default().to_string_lossy(),
                row.id
            ),
            term: row.term,
            reading: row.reading,
            source: pack.value("title").into(),
            language: pack.value("language").into(),
            definitions: serde_json::from_str(&row.definitions)?,
            rules: forms::words(&row.rules).map(str::to_owned).collect(),
            route: route.into(),
            inflection: labels.to_vec(),
            frequencies: vec![],
            pitches: vec![],
            morphology: vec![],
            lookup_length: 0,
        })
    }

    pub fn lookup(
        &self,
        text: &str,
        language: &str,
        target: Option<&str>,
        limit: Option<usize>,
        tolerant: bool,
    ) -> Result<Vec<Entry>> {
        let term = key(text, language);
        if term.is_empty() || term.chars().count() > 2000 {
            return Ok(vec![]);
        }
        let packs = self.active(language, target);
        let keys = spelling_keys(&term, language);
        let row_limit = limit.map_or(-1, |n| n as i64);
        if language == "ar" {
            return self.arabic_lookup(&packs, &term, row_limit);
        }
        let fold = (tolerant && language == "tr").then(|| folded(&term));
        let mut found = forms::lookup(
            &self.databases,
            &packs,
            keys.iter().cloned().collect(),
            language == "tr",
            row_limit,
            fold.as_deref(),
        )?;
        let mut entries = IndexMap::new();
        let mut append = |rows: Vec<EntryRow>, route: &str, labels: &[String]| -> Result<()> {
            for row in rows {
                let id = (row.pack, row.id);
                if let indexmap::map::Entry::Vacant(slot) = entries.entry(id) {
                    slot.insert(self.entry(row, route, labels)?);
                }
            }
            Ok(())
        };
        for (k, rows) in std::mem::take(&mut found.groups) {
            append(
                rows,
                if keys.contains(&k) { "exact" } else { "form" },
                &found.labels(&k),
            )?;
        }
        if let Some(fold) = fold {
            let mut candidates = IndexMap::from([(term.clone(), "spelling")]);
            for (target, labels) in std::mem::take(&mut found.spelling_forms) {
                if forms::words(&term).count() == 1
                    && forms::words(&target).count() > 1
                    && folded(&forms::words(&target).collect::<String>()) != fold
                {
                    continue;
                }
                found.remember(&term, &target, 1, &labels)?;
                candidates.insert(target, "form spelling");
            }
            for (k, route) in candidates {
                let rows =
                    read_entries(&self.databases, &packs, FOLDED, &[&folded(&k), &row_limit])?;
                append(rows, route, &found.labels(&k))?;
            }
        }
        if entries.is_empty() && language == "ru" && tolerant {
            let mut recovered = IndexMap::new();
            let text: Vec<_> = term.chars().collect();
            let positions: Vec<_> = text
                .iter()
                .enumerate()
                .filter_map(|(i, c)| matches!(c, 'е' | 'ё').then_some(i))
                .collect();
            if positions.len() <= 6 {
                for mask in 1..(1 << positions.len()) {
                    let mut variant = text.clone();
                    for (bit, &i) in positions.iter().enumerate() {
                        if mask & (1 << bit) != 0 {
                            variant[i] = if text[i] == 'е' { 'ё' } else { 'е' };
                        }
                    }
                    for entry in self.lookup(
                        &variant.into_iter().collect::<String>(),
                        language,
                        target,
                        limit,
                        false,
                    )? {
                        let key = entry.id.clone();
                        recovered.entry(key).or_insert_with(|| entry.recovered());
                    }
                    if limit.is_some_and(|n| recovered.len() >= n) {
                        break;
                    }
                }
            }
            return Ok(recovered
                .into_values()
                .take(limit.unwrap_or(usize::MAX))
                .collect());
        }
        let mut result: Vec<_> = entries
            .into_values()
            .take(limit.unwrap_or(usize::MAX))
            .collect();
        self.attach_metadata(&mut result, language)?;
        Ok(result)
    }

    pub(crate) fn attach_metadata(&self, entries: &mut [Entry], language: &str) -> Result<()> {
        let packs = self.active(language, None);
        let mut cache = HashMap::new();
        for entry in entries {
            let pair = (entry.term.clone(), entry.reading.clone());
            if let std::collections::hash_map::Entry::Vacant(slot) = cache.entry(pair.clone()) {
                let (term, reading) = (key(&pair.0, language), key(&pair.1, language));
                let mut frequencies = vec![];
                let mut pitches = vec![];
                for &i in &packs {
                    let pack = &self.packs[i];
                    let has = |kind| pack.value(kind).parse::<u64>().unwrap_or(0) > 0;
                    if has("frequencies") {
                        let mut stmt = self.databases[i].prepare_cached("SELECT rank,label,reading_key FROM frequencies WHERE key=? AND reading_key IN ('',?)")?;
                        let mut rows = stmt.query([&term, &reading])?;
                        while let Some(row) = rows.next()? {
                            let f = Frequency {
                                source: pack.value("title").into(),
                                rank: row.get(0)?,
                                label: row.get(1)?,
                                reading: row.get(2)?,
                                mode: pack
                                    .metadata
                                    .get("frequency_mode")
                                    .cloned()
                                    .unwrap_or_else(|| "rank-based".into()),
                            };
                            if !frequencies.contains(&f) {
                                frequencies.push(f)
                            }
                        }
                    }
                    if language == "ja" && has("pitches") {
                        let mut stmt = self.databases[i].prepare_cached(
                            "SELECT reading,data FROM pitches WHERE key=? AND reading_key=?",
                        )?;
                        let readings =
                            spelling_keys(if reading.is_empty() { &term } else { &reading }, "ja");
                        for k in spelling_keys(&term, "ja") {
                            for r in &readings {
                                let mut rows = stmt.query([&k, r])?;
                                while let Some(row) = rows.next()? {
                                    let mut pitch: Value =
                                        serde_json::from_str(row.get_ref(1)?.as_str()?)?;
                                    pitch["reading"] = row.get::<_, String>(0)?.into();
                                    pitch["source"] = pack.value("title").into();
                                    if !pitches.contains(&pitch) {
                                        pitches.push(pitch)
                                    }
                                }
                            }
                        }
                    }
                }
                slot.insert((frequencies, pitches));
            }
            (entry.frequencies, entry.pitches) = cache[&pair].clone();
        }
        Ok(())
    }
}

pub(crate) fn harmonic_rank<'a>(entries: impl Iterator<Item = &'a Entry>) -> Option<f64> {
    harmonic_frequency_rank(entries.flat_map(|entry| &entry.frequencies))
}

pub(crate) fn harmonic_frequency_rank<'a>(frequencies: impl Iterator<Item = &'a Frequency>) -> Option<f64> {
    let mut ranks: IndexMap<&str, f64> = IndexMap::new();
    for frequency in frequencies {
        if frequency.mode != "rank-based" {
            continue;
        }
        if let Some(rank) = frequency.rank.filter(|r| r.is_finite() && *r > 0.) {
            ranks
                .entry(&frequency.source)
                .and_modify(|v| *v = v.min(rank))
                .or_insert(rank);
        }
    }
    let min = ranks.values().copied().reduce(f64::min)?;
    Some(min * (ranks.len() as f64 / ranks.values().map(|n| min / n).sum::<f64>()))
}
