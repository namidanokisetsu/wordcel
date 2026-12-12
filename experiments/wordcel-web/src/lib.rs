mod arabic;
pub mod audio;
pub mod deconjugator;
pub mod forms;
pub mod history;
pub mod import;
pub mod inventory;
pub mod japanese;
pub mod language;
pub mod lookup;
pub mod media;
pub mod ocr;
mod pointed;
pub mod region;
pub mod render;
pub mod romaji;
pub mod search;
pub mod translation;
pub mod turkish;

use rusqlite::{Connection, OpenFlags, ToSql};
use serde::Serialize;
use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Serialize)]
pub struct EntryRow {
    pub pack: usize,
    pub id: i64,
    pub term: String,
    pub reading: String,
    pub rules: String,
    pub definitions: String,
}

pub fn open_packs(paths: Vec<PathBuf>) -> Result<Vec<Connection>> {
    paths
        .into_iter()
        .map(|path| {
            Ok(Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?)
        })
        .collect()
}

const EXACT: &str = "SELECT id,term,reading,rules,definitions FROM terms
             WHERE key=?1 OR reading_key=?1 ORDER BY score DESC,id LIMIT ?2";
pub const FOLDED: &str = "SELECT id,term,reading,rules,definitions FROM terms
             WHERE folded=?1 ORDER BY score DESC,id LIMIT ?2";
pub fn gloss_sql(exact: bool) -> String {
    let meaning = "EXISTS (
                 SELECT 1 FROM json_tree(t.definitions) j WHERE j.type='text' AND (
                     lower(j.value) IN (?2, 'to ' || ?2)
                     OR lower(j.value) LIKE ?2 || ';%'
                     OR lower(j.value) LIKE ?2 || ' (%'
                     OR lower(j.value) LIKE 'to ' || ?2 || ' (%'
                     OR lower(j.value) LIKE ?2 || ',%'))";
    let clause = if exact {
        format!("AND {meaning} ORDER BY")
    } else {
        format!("ORDER BY {meaning} DESC,")
    };
    format!("SELECT t.id,t.term,t.reading,t.rules,t.definitions FROM gloss_search g JOIN terms t ON t.id=g.rowid
             WHERE gloss_search MATCH ?1 {clause} t.score DESC, length(t.term), rank LIMIT ?3")
}

pub fn read_entries(
    packs: &[Connection],
    selected: &[usize],
    sql: &str,
    params: &[&dyn ToSql],
) -> Result<Vec<EntryRow>> {
    let mut entries = Vec::new();
    for &pack in selected {
        let db = packs.get(pack).ok_or("Unknown dictionary pack")?;
        let mut stmt = db.prepare_cached(sql)?;
        let mut rows = stmt.query(params)?;
        while let Some(row) = rows.next()? {
            entries.push(EntryRow {
                pack,
                id: row.get(0)?,
                term: row.get(1)?,
                reading: row.get(2)?,
                rules: row.get(3)?,
                definitions: row.get(4)?,
            });
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_apply_per_pack_before_search_merges_entries() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE terms(id INTEGER PRIMARY KEY, term, reading, rules, definitions, key, reading_key, score);
             INSERT INTO terms VALUES (1,'a','','','[]','a','',0),
                                      (2,'b','a','','[]','b','a',5),
                                      (3,'a','a','','[]','a','a',5);",
        )?;
        let packs = [db];
        for (limit, ids) in [(1, vec![2]), (-1, vec![2, 3, 1])] {
            let rows = read_entries(&packs, &[0], EXACT, &[&"a", &limit])?;
            assert_eq!(rows.iter().map(|row| row.id).collect::<Vec<_>>(), ids);
        }
        Ok(())
    }
}
