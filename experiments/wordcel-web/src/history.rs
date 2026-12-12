use crate::{import::gloss, lookup::Entry, Result};
use caseless::Caseless;
use indexmap::{IndexMap, IndexSet};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

fn normalized(value: &str) -> String {
    value.nfkc().default_case_fold().collect()
}

#[derive(Deserialize)]
pub struct Word {
    pub language: String,
    pub term: String,
    pub reading: String,
    pub source: String,
    pub definitions: Vec<Value>,
    #[serde(default)]
    pub lookup_length: usize,
}
#[derive(Deserialize)]
pub struct Visit {
    pub language: String,
    pub form: String,
    pub context: String,
    pub start: usize,
    pub end: usize,
    pub entries: Vec<Word>,
}

impl Visit {
    pub fn new(
        language: &str,
        form: &str,
        context: &str,
        start: usize,
        end: usize,
        entries: &[Entry],
    ) -> Self {
        Self {
            language: language.into(),
            form: form.into(),
            context: context.into(),
            start,
            end,
            entries: entries
                .iter()
                .map(|e| Word {
                    language: e.language.clone(),
                    term: e.term.clone(),
                    reading: e.reading.clone(),
                    source: e.source.clone(),
                    definitions: e.definitions.clone(),
                    lookup_length: e.lookup_length,
                })
                .collect(),
        }
    }
}

pub struct Store(Connection);

fn index(
    db: &Connection,
    value: &str,
    kind: &str,
    encounter: Option<i64>,
    word: Option<i64>,
    source: &str,
) -> Result<()> {
    let folded = normalized(value);
    db.execute(
        "INSERT INTO texts(encounter,word,kind,source,value,folded) VALUES(?,?,?,?,?,?)",
        params![encounter, word, kind, source, value, folded],
    )?;
    let id = db.last_insert_rowid();
    let mut insert = db.prepare_cached("INSERT OR IGNORE INTO grams VALUES(?,?)")?;
    let chars: Vec<_> = folded.chars().collect();
    for size in 1..=3 {
        for chunk in chars.windows(size) {
            insert.execute(params![chunk.iter().collect::<String>(), id])?;
        }
    }
    Ok(())
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(include_str!("history/schema.sql"))?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version == 0 {
            let tx = db.unchecked_transaction()?;
            let mut ids = tx.prepare("SELECT id,form FROM encounters")?;
            for row in ids.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
                let (id, form) = row?;
                let form = normalized(&form);
                let mut words = tx.prepare("SELECT w.id,w.headword,w.reading FROM words w JOIN encounter_words ew ON ew.word=w.id WHERE ew.encounter=?")?;
                let values = words
                    .query_map([id], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            [
                                normalized(&r.get::<_, String>(1)?),
                                normalized(&r.get::<_, String>(2)?),
                            ],
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                if values.iter().any(|(_, v)| v.contains(&form)) {
                    for (word, v) in values {
                        if !v.contains(&form)
                            && v.iter().any(|s| !s.is_empty() && form.starts_with(s))
                        {
                            tx.execute(
                                "DELETE FROM encounter_words WHERE encounter=? AND word=?",
                                [id, word],
                            )?;
                        }
                    }
                }
            }
            drop(ids);
            tx.execute_batch("DELETE FROM words WHERE NOT EXISTS(SELECT 1 FROM encounter_words WHERE word=words.id); PRAGMA user_version=1;")?;
            tx.commit()?;
        } else if version != 1 {
            return Err("Unsupported history version.".into());
        }
        Ok(Self(db))
    }

    pub fn record(&mut self, v: &Visit, time: f64) -> Result<i64> {
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT INTO encounters(timestamp,language,form,context,start,end) VALUES(?,?,?,?,?,?)",
            params![
                time,
                v.language,
                v.form,
                v.context,
                v.start as i64,
                v.end as i64
            ],
        )?;
        let id = tx.last_insert_rowid();
        index(&tx, &v.form, "form", Some(id), None, "")?;
        index(&tx, &v.context, "context", Some(id), None, "")?;
        let max = v
            .entries
            .iter()
            .map(|e| e.lookup_length)
            .max()
            .unwrap_or_default();
        let mut groups = IndexMap::<_, IndexMap<_, IndexSet<String>>>::new();
        for e in v
            .entries
            .iter()
            .filter(|e| e.lookup_length == 0 || e.lookup_length == max)
        {
            groups
                .entry([&e.language, &e.term, &e.reading])
                .or_default()
                .entry(&e.source)
                .or_default()
                .extend(e.definitions.iter().map(gloss).filter(|s| !s.is_empty()));
        }
        for (position, (key, sources)) in groups.into_iter().enumerate() {
            tx.execute(
                "INSERT OR IGNORE INTO words(language,headword,reading) VALUES(?,?,?)",
                key,
            )?;
            let word: i64 = tx.query_row(
                "SELECT id FROM words WHERE language=? AND headword=? AND reading=?",
                key,
                |r| r.get(0),
            )?;
            tx.execute(
                "INSERT INTO encounter_words VALUES(?,?,?)",
                params![id, word, position as i64],
            )?;
            if !tx
                .prepare_cached("SELECT 1 FROM texts WHERE word=? AND kind='word'")?
                .exists([word])?
            {
                for s in &key[1..] {
                    index(&tx, s, "word", None, Some(word), "")?;
                }
            }
            for (source, defs) in sources {
                let value = defs.into_iter().collect::<Vec<_>>().join("\n");
                let old: Option<String> = tx
                    .query_row(
                        "SELECT value FROM texts WHERE word=? AND kind='definition' AND source=?",
                        params![word, source],
                        |r| r.get(0),
                    )
                    .optional()?;
                if old.as_ref() == Some(&value) {
                    continue;
                }
                tx.execute(
                    "DELETE FROM texts WHERE word=? AND kind='definition' AND source=?",
                    params![word, source],
                )?;
                index(&tx, &value, "definition", None, Some(word), source)?;
            }
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn delete(&mut self, id: Option<i64>, before: Option<f64>) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute(
            "DELETE FROM encounters WHERE (?1 IS NULL OR id=?1) AND (?2 IS NULL OR timestamp<?2)",
            params![id, before],
        )?;
        tx.execute(
            "DELETE FROM words WHERE NOT EXISTS(SELECT 1 FROM encounter_words WHERE word=words.id)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn search(
        &self,
        query: &str,
        language: &str,
        offset: usize,
        limit: usize,
        forms: impl FnOnce() -> Result<Vec<String>>,
    ) -> Result<Value> {
        let db = &self.0;
        let query = normalized(query.trim());
        db.execute_batch("CREATE TEMP TABLE IF NOT EXISTS matches(id INTEGER PRIMARY KEY,rank INTEGER,excerpt TEXT); DELETE FROM matches;")?;
        let collect = |q: &str, base: bool| -> Result<()> {
            let chars: Vec<_> = q.chars().collect();
            if chars.is_empty() {
                return Ok(());
            }
            let mut count = db.prepare_cached("SELECT count(*) FROM grams WHERE gram=?")?;
            let mut best = None;
            for chunk in chars.windows(chars.len().min(3)) {
                let gram = chunk.iter().collect::<String>();
                let n: i64 = count.query_row([&gram], |r| r.get(0))?;
                if n == 0 {
                    return Ok(());
                }
                if best.as_ref().is_none_or(|(size, _)| n < *size) {
                    best = Some((n, gram))
                }
            }
            let mut rows = db.prepare_cached(
                "SELECT coalesce(t.encounter,ew.encounter),t.kind,t.folded,t.value,t.source
 FROM grams g JOIN texts t ON t.id=g.text LEFT JOIN encounter_words ew ON ew.word=t.word
 WHERE g.gram=? AND instr(t.folded,?)>0 ORDER BY t.id",
            )?;
            let mut insert = db.prepare_cached("INSERT INTO matches VALUES(?,?,?) ON CONFLICT(id) DO UPDATE SET rank=excluded.rank,excerpt=excluded.excerpt WHERE excluded.rank<matches.rank")?;
            let mut matches = rows.query(params![best.unwrap().1, q])?;
            while let Some(row) = matches.next()? {
                let id: i64 = row.get(0)?;
                let kind: String = row.get(1)?;
                let folded: String = row.get(2)?;
                let rank = match kind.as_str() {
                    "word" if base && folded == q => 2,
                    _ if base => continue,
                    "word" | "form" => i32::from(folded != q),
                    "definition" => 3,
                    _ => 4,
                };
                let mut excerpt = String::new();
                if rank == 3 {
                    let i = folded[..folded.find(q).unwrap()].chars().count();
                    let start = i.saturating_sub(40);
                    excerpt = format!(
                        "{}: {}",
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(3)?
                            .chars()
                            .skip(start)
                            .take(i - start + chars.len() + 100)
                            .collect::<String>()
                    );
                }
                insert.execute(params![id, rank, excerpt])?;
            }
            Ok(())
        };
        if !query.is_empty() {
            collect(&query, false)?;
            let mut direct = db.prepare_cached(
                "SELECT 1 FROM matches m JOIN encounters e ON e.id=m.id
                WHERE m.rank<2 AND (?1='' OR e.language=?1)",
            )?;
            if !direct.exists([language])? {
                for form in forms()? {
                    collect(&normalized(&form), true)?;
                }
            }
        }
        let source = if query.is_empty() {
            "encounters e LEFT JOIN matches m ON e.id=m.id"
        } else {
            "encounters e JOIN matches m ON e.id=m.id"
        };
        let from = format!("FROM {source} WHERE (?1='' OR e.language=?1)");
        let total: i64 =
            db.query_row(&format!("SELECT count(*) {from}"), [language], |r| r.get(0))?;
        let mut rows = db.prepare(&format!("SELECT e.id,e.timestamp,e.language,e.form,e.context,e.start,e.end,coalesce(m.excerpt,'')
            {from} ORDER BY m.rank,e.timestamp DESC,e.id DESC LIMIT ?2 OFFSET ?3"))?;
        let mut words = db.prepare_cached("SELECT w.language,w.headword,w.reading FROM encounter_words ew JOIN words w ON w.id=ew.word WHERE ew.encounter=? ORDER BY ew.position")?;
        let found = rows
            .query_map(params![language, limit as i64, offset as i64], |r| {
                let id: i64 = r.get(0)?;
                let labels = words
                    .query_map([id], |row| {
                        Ok([row.get::<_, String>(0)?, row.get(1)?, row.get(2)?])
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(json!({
                    "id": id, "timestamp": r.get::<_, f64>(1)?,
                    "language": r.get::<_, String>(2)?, "form": r.get::<_, String>(3)?,
                    "context": r.get::<_, String>(4)?, "start": r.get::<_, Option<i64>>(5)?,
                    "end": r.get::<_, Option<i64>>(6)?, "words": labels,
                    "excerpt": r.get::<_, String>(7)?
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let languages = db
            .prepare("SELECT DISTINCT language FROM encounters ORDER BY language")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"rows":found,"total":total,"languages":languages}))
    }
}
