use crate::{read_entries, EntryRow, Result, EXACT};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Default, Serialize)]
pub struct FormMatches {
    pub(crate) groups: Vec<(String, Vec<EntryRow>)>,
    pub(crate) spelling_forms: Vec<(String, String)>,
    depths: HashMap<String, usize>,
    paths: HashMap<String, Vec<Vec<String>>>,
}

pub(crate) fn words(text: &str) -> impl Iterator<Item = &str> {
    // Python str.split also treats the four ASCII information separators as spaces.
    text.split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .filter(|word| !word.is_empty())
}

fn compound_matches(surface: &str, target: &str) -> bool {
    words(target).nth(1).is_none() || words(target).collect::<String>() == surface
}

impl FormMatches {
    pub(crate) fn labels(&self, key: &str) -> Vec<String> {
        match self.paths.get(key).map(Vec::as_slice) {
            None | Some([]) => vec![],
            Some([one]) => one.clone(),
            Some(paths) => vec![paths
                .iter()
                .map(|p| p.join(" · "))
                .collect::<Vec<_>>()
                .join(" OR ")],
        }
    }

    pub(crate) fn remember(
        &mut self,
        parent: &str,
        target: &str,
        depth: usize,
        raw: &str,
    ) -> Result<()> {
        if self.depths.get(target).is_some_and(|&seen| seen < depth) {
            return Ok(());
        }
        if self.depths.get(target).is_some_and(|&seen| seen > depth) {
            self.paths.remove(target);
        }
        self.depths.insert(target.to_owned(), depth);
        let mut labels: Vec<String> = serde_json::from_str(raw)?;
        if labels.is_empty() {
            labels.push("inflected form".into());
        }
        let parents = self
            .paths
            .get(parent)
            .cloned()
            .unwrap_or_else(|| vec![vec![]]);
        let paths = self.paths.entry(target.to_owned()).or_default();
        for mut path in parents {
            if paths.len() == 8 {
                break;
            }
            path.extend_from_slice(&labels);
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        Ok(())
    }
}

pub fn lookup(
    packs: &[Connection],
    selected: &[usize],
    mut keys: Vec<String>,
    turkish: bool,
    limit: i64,
    folded_key: Option<&str>,
) -> Result<FormMatches> {
    let mut selected_keys: HashSet<_> = keys.iter().cloned().collect();
    let mut frontier: BTreeSet<_> = keys.iter().cloned().collect();
    let mut result = FormMatches::default();
    result
        .depths
        .extend(keys.iter().cloned().map(|key| (key, 0)));
    for depth in 1..=3 {
        let mut following = BTreeSet::new();
        for &pack in selected {
            let db = packs.get(pack).ok_or("Unknown dictionary pack")?;
            let mut stmt =
                db.prepare_cached("SELECT target,labels FROM forms WHERE key=? LIMIT 64")?;
            for candidate in &frontier {
                let single = turkish && words(candidate).count() == 1;
                let mut rows = stmt.query([candidate])?;
                while let Some(row) = rows.next()? {
                    let target: String = row.get(0)?;
                    if single && !compound_matches(candidate, &target) {
                        continue;
                    }
                    result.remember(candidate, &target, depth, row.get_ref(1)?.as_str()?)?;
                    if keys.len() < 128 && selected_keys.insert(target.clone()) {
                        keys.push(target.clone());
                        following.insert(target);
                    }
                }
            }
        }
        if following.is_empty() {
            break;
        }
        frontier = following;
    }
    // Fetch in discovery order, keeping the direct spelling ahead of redirects.
    for key in keys {
        let rows = read_entries(packs, selected, EXACT, &[&key, &limit])?;
        if !rows.is_empty() {
            result.groups.push((key, rows));
        }
    }
    if let Some(folded) = folded_key {
        for &pack in selected {
            let mut stmt = packs[pack]
                .prepare_cached("SELECT target,labels FROM forms WHERE folded=? LIMIT 64")?;
            let mut rows = stmt.query([folded])?;
            while let Some(row) = rows.next()? {
                result.spelling_forms.push((row.get(0)?, row.get(1)?));
            }
        }
    }
    Ok(result)
}
