use crate::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;

pub struct Repository(Connection);
#[derive(Clone)]
pub struct Clip {
    pub source: String,
    pub filename: String,
    pub data: Vec<u8>,
}

impl Repository {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.execute_batch("PRAGMA query_only=ON;PRAGMA trusted_schema=OFF;")?;
        for (table, required) in [
            (
                "entries",
                &["id", "expression", "reading", "source", "file"][..],
            ),
            ("android", &["id", "file", "source", "data"][..]),
        ] {
            let mut stmt = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
            let columns = stmt
                .query_map([table], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if !required
                .iter()
                .all(|field| columns.iter().any(|name| name == field))
            {
                return Err("Invalid audio database.".into());
            }
        }
        Ok(Self(db))
    }
    pub fn sources(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .0
            .prepare("SELECT DISTINCT source FROM entries ORDER BY source")?;
        let names = stmt
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(names)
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
        let mut stmt = self.0.prepare_cached(
            "SELECT id,file,source FROM entries WHERE expression=?1 AND reading IS ?2",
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
                let source: String = row.get(2)?;
                if strict && !preference.contains_key(&source) {
                    continue;
                }
                candidates.push((
                    preference.get(&source).copied().unwrap_or(preference.len()),
                    source,
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                ));
            }
        }
        candidates.sort_unstable();
        let mut clips = self.0.prepare_cached(
            "SELECT data FROM android WHERE file=? AND source=? ORDER BY id LIMIT 1",
        )?;
        for (_, source, _, filename) in candidates {
            if let Some(data) = clips
                .query_row([&filename, &source], |row| row.get(0))
                .optional()?
            {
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
