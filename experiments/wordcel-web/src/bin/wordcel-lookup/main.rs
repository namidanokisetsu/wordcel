//! Read indexed rows for the trial's persistent Search worker.
mod forms;

use rusqlite::{Connection, OpenFlags, ToSql};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Lookup {
    Forms {
        key: String,
        language: String,
        folded_key: Option<String>,
    },
    Folded {
        keys: Vec<String>,
    },
    ExactGloss {
        query: String,
        plain: String,
    },
}

#[derive(Deserialize)]
struct Request {
    #[serde(flatten)]
    lookup: Lookup,
    packs: Vec<usize>,
    limit: i64,
}

#[derive(Serialize)]
struct EntryRow {
    pack: usize,
    id: i64,
    term: String,
    reading: String,
    rules: String,
    definitions: String,
}

fn open_packs(paths: Vec<PathBuf>) -> Result<Vec<Connection>> {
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
const FOLDED: &str = "SELECT id,term,reading,rules,definitions FROM terms
             WHERE folded=?1 ORDER BY score DESC,id LIMIT ?2";
const EXACT_GLOSS: &str = "SELECT t.id,t.term,t.reading,t.rules,t.definitions
             FROM gloss_search g JOIN terms t ON t.id=g.rowid
             WHERE gloss_search MATCH ?1 AND EXISTS (
                 SELECT 1 FROM json_tree(t.definitions) j WHERE j.type='text' AND (
                     lower(j.value) IN (?2, 'to ' || ?2)
                     OR lower(j.value) LIKE ?2 || ';%'
                     OR lower(j.value) LIKE ?2 || ' (%'
                     OR lower(j.value) LIKE 'to ' || ?2 || ' (%'
                     OR lower(j.value) LIKE ?2 || ',%'))
             ORDER BY t.score DESC, length(t.term), rank LIMIT ?3";

fn read_entries(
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

fn main() -> Result<()> {
    let mut input = io::stdin().lock().lines();
    let paths = input.next().ok_or("Missing pack list")??;
    let packs = open_packs(serde_json::from_str(&paths)?)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(out, "null")?;
    out.flush()?;
    for line in input {
        let Request {
            lookup,
            packs: selected,
            limit,
        } = serde_json::from_str(&line?)?;
        match lookup {
            Lookup::Forms {
                key,
                language,
                folded_key,
            } => serde_json::to_writer(
                &mut out,
                &forms::lookup(
                    &packs,
                    &selected,
                    key,
                    language == "tr",
                    limit,
                    folded_key.as_deref(),
                )?,
            )?,
            Lookup::Folded { keys } => {
                let mut groups = Vec::with_capacity(keys.len());
                for key in keys {
                    groups.push(read_entries(&packs, &selected, FOLDED, &[&key, &limit])?);
                }
                serde_json::to_writer(&mut out, &groups)?;
            }
            Lookup::ExactGloss { query, plain } => serde_json::to_writer(
                &mut out,
                &read_entries(&packs, &selected, EXACT_GLOSS, &[&query, &plain, &limit])?,
            )?,
        }
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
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
