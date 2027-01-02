pub mod playback;

use crate::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;

pub struct Repository {
    db: Connection,
    turkdict: bool,
}
#[derive(Clone)]
pub struct Clip {
    pub source: String,
    pub filename: String,
    pub data: Vec<u8>,
}
type Match = (String, i64, String);

impl Repository {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.execute_batch("PRAGMA query_only=ON;PRAGMA trusted_schema=OFF;")?;
        let has_columns = |table, required: &[&str]| -> Result<bool> {
            let mut stmt = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
            let columns = stmt
                .query_map([table], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(required
                .iter()
                .all(|field| columns.iter().any(|name| name == field)))
        };
        let turkdict = has_columns("pronunciation", &["id", "key", "provider", "opus"])?;
        if !turkdict
            && !(has_columns(
                "entries",
                &["id", "expression", "reading", "source", "file"],
            )? && has_columns("android", &["id", "file", "source", "data"])?)
        {
            return Err("Invalid audio database.".into());
        }
        Ok(Self { db, turkdict })
    }

    pub fn sources(&self) -> Result<Vec<String>> {
        let sql = if self.turkdict {
            "SELECT DISTINCT provider FROM pronunciation ORDER BY provider"
        } else {
            "SELECT DISTINCT source FROM entries ORDER BY source"
        };
        let mut stmt = self.db.prepare(sql)?;
        let names = stmt
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(names)
    }
    fn matches(&self, word: &str, reading: &str) -> Result<Vec<Match>> {
        if self.turkdict {
            let mut stmt = self.db.prepare_cached(
                "SELECT provider, id, key || '.opus' FROM pronunciation WHERE key=?1",
            )?;
            let key = crate::lookup::key(word, "tr");
            return Ok(stmt
                .query_map([key], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?);
        }
        let mut stmt = self.db.prepare_cached(
            "SELECT id,file,source FROM entries WHERE expression=?1 AND reading IS ?2
             AND EXISTS (SELECT 1 FROM android WHERE android.file=entries.file AND android.source=entries.source)",
        )?;
        let variants = [Some(word), Some(""), None];
        let exact = [Some(reading)];
        let mut candidates = Vec::new();
        for variant in if reading.is_empty() {
            &variants[..]
        } else {
            &exact[..]
        } {
            let mut rows = stmt.query((word, variant))?;
            while let Some(row) = rows.next()? {
                candidates.push((row.get(2)?, row.get(0)?, row.get(1)?));
            }
        }
        Ok(candidates)
    }

    pub fn matching_sources(&self, word: &str, reading: &str) -> Result<Vec<String>> {
        let mut sources: Vec<_> = self
            .matches(word, reading)?
            .into_iter()
            .map(|(source, _, _)| source)
            .collect();
        sources.sort_unstable();
        sources.dedup();
        Ok(sources)
    }

    pub fn load(
        &self,
        word: &str,
        reading: &str,
        sources: &[String],
        strict: bool,
    ) -> Result<Option<Clip>> {
        let mut preference = HashMap::new();
        for (i, source) in sources.iter().enumerate() {
            preference.entry(source).or_insert(i);
        }
        let mut candidates = self.matches(word, reading)?;
        if strict {
            candidates.retain(|(source, _, _)| preference.contains_key(source));
        }
        candidates.sort_unstable_by(|a, b| {
            preference
                .get(&a.0)
                .copied()
                .unwrap_or(preference.len())
                .cmp(&preference.get(&b.0).copied().unwrap_or(preference.len()))
                .then_with(|| a.cmp(b))
        });
        let sql = if self.turkdict {
            "SELECT opus FROM pronunciation WHERE id=?1"
        } else {
            "SELECT data FROM android WHERE file=?1 AND source=?2 ORDER BY id LIMIT 1"
        };
        let mut clips = self.db.prepare_cached(sql)?;
        for (source, id, filename) in candidates {
            let data = if self.turkdict {
                clips.query_row([id], |row| row.get(0)).optional()?
            } else {
                clips
                    .query_row([&filename, &source], |row| row.get(0))
                    .optional()?
            };
            if let Some(data) = data {
                return Ok(Some(Clip {
                    source,
                    filename,
                    data,
                }));
            }
        }
        Ok(None)
    }
}
