use crate::{forms, inventory::Library, read_entries, EntryRow, Result, FOLDED};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use unicode_normalization::{char::canonical_combining_class, UnicodeNormalization};

pub fn key(text: &str, language: &str) -> String {
    text.nfkc()
        .map(|c| match (language, c) {
            ("tr", 'I') => 'ı',
            ("tr", 'İ') => 'i',
            ("tr", '’' | 'ʼ') => '\'',
            ("ar", 'ک') => 'ك',
            ("ar", 'ی') => 'ي',
            _ => c,
        })
        .collect::<String>()
        .trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .to_lowercase()
}

pub fn folded(text: &str) -> String {
    key(text, "tr")
        .replace('ı', "i")
        .nfd()
        .filter(|&c| canonical_combining_class(c) == 0)
        .collect()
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
    pub morphology: Vec<Value>,
    pub lookup_length: usize,
}

impl Library {
    fn entry(&self, row: EntryRow, route: &str, labels: &[String]) -> Result<Entry> {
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
