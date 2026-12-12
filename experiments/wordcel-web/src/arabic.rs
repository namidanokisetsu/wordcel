use crate::{forms::words, inventory::Library, lookup::Entry, read_entries, Result, EXACT};
use indexmap::IndexMap;
use std::collections::{BTreeSet, HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

fn vowel(c: char) -> bool {
    matches!(c, '\u{64b}'..='\u{652}' | '\u{670}')
}
fn letters(s: &str) -> impl Iterator<Item = char> + '_ {
    s.nfkc().filter(|c| *c != 'ـ').map(|c| match c {
        'ک' => 'ك',
        'ی' => 'ي',
        _ => c,
    })
}
pub fn spelling(s: &str) -> String {
    letters(s).filter(|c| !vowel(*c)).collect()
}
pub(crate) fn headword<'a>(term: &'a str, reading: &'a str) -> &'a str {
    if reading.chars().any(vowel) && spelling(term) == spelling(reading) {
        reading
    } else {
        term
    }
}

fn clusters(s: &str) -> Vec<(char, u32)> {
    let mut result = Vec::new();
    for c in letters(s) {
        if vowel(c) {
            if let Some((_, marks)) = result.last_mut() {
                *marks |= if c == '\u{670}' {
                    256
                } else {
                    1u32 << (c as u32 - 0x64b)
                };
                continue;
            }
        }
        result.push((c, 0u32));
    }
    result
}
fn compatible(query: &str, surface: &str) -> bool {
    if !query.chars().any(vowel) || !surface.chars().any(vowel) {
        return true;
    }
    let a = clusters(query);
    let b = clusters(surface);
    a.len() == b.len()
        && a.into_iter()
            .zip(b)
            .all(|((x, m), (y, n))| x == y && m & n == m)
}

type Rules = BTreeSet<String>;
fn rules(raw: &str, labels: &[String]) -> Rules {
    let mut result: Rules = words(raw).map(str::to_owned).collect();
    if result.is_empty() {
        let tags: HashSet<_> = labels.iter().flat_map(|s| words(s)).collect();
        if [
            "perfective",
            "imperfective",
            "indicative",
            "subjunctive",
            "jussive",
            "imperative",
            "participle",
        ]
        .iter()
        .any(|t| tags.contains(t))
        {
            result.insert("v".into());
        } else if [
            "triptote",
            "diptote",
            "definite",
            "indefinite",
            "construct",
            "genitive",
            "accusative",
            "nominative",
        ]
        .iter()
        .any(|t| tags.contains(t))
        {
            result.extend(["n", "adj", "num"].map(str::to_owned));
        }
    }
    result
}

impl Library {
    pub(crate) fn arabic_recovery(&self, text: &str) -> Result<Vec<Entry>> {
        let plain = text.replace('ـ', "");
        let stripped: String = plain
            .chars()
            .filter(|c| !matches!(c, '\u{64b}'..='\u{652}'))
            .collect();
        for candidate in indexmap::IndexSet::from([&plain, &stripped]) {
            if candidate == text {
                continue;
            }
            let entries: Vec<_> = self
                .lookup(candidate, "ar", None, Some(60), false)?
                .into_iter()
                .filter(|e| e.route.starts_with("form") || compatible(text, &e.reading))
                .map(Entry::recovered)
                .collect();
            if !entries.is_empty() {
                return Ok(entries);
            }
        }
        let surface = stripped.strip_prefix(['و', 'ف']).unwrap_or(&stripped);
        if let Some(verb) = surface.strip_prefix('س').filter(|v| {
            v.starts_with(['أ', 'ن', 'ي', 'ت']) && v.chars().nth(1).is_some() && !v.contains('\n')
        }) {
            let mut entries = self.lookup(verb, "ar", None, Some(60), false)?;
            entries.retain(|e| e.route.starts_with("form") && e.rules.iter().any(|r| r == "v"));
            for e in &mut entries {
                e.route = "form".into();
                e.inflection.insert(0, "future".into());
            }
            return Ok(entries);
        }
        Ok(vec![])
    }

    fn arabic_entries(
        &self,
        packs: &[usize],
        term: &str,
        limit: i64,
        form: bool,
    ) -> Result<Vec<Entry>> {
        let mut entries = vec![];
        for &i in packs {
            let aliases = self.packs[i].value("arabic_alias_version") == "1";
            let mut rows = read_entries(&self.databases, &[i], EXACT, &[&term, &limit])?;
            let direct = rows.len();
            if aliases {
                let ids: HashSet<_> = rows.iter().map(|r| r.id).collect();
                let extra=read_entries(&self.databases,&[i],
                    "SELECT t.id,t.term,t.reading,t.rules,t.definitions FROM arabic_terms a JOIN terms t ON t.id=a.term_id WHERE a.alias=? ORDER BY t.score DESC,t.id LIMIT ?",
                    &[&spelling(term),&limit])?;
                rows.extend(extra.into_iter().filter(|r| !ids.contains(&r.id)));
            }
            for (j, row) in rows.into_iter().enumerate() {
                if aliases
                    && !compatible(
                        term,
                        if row.reading.is_empty() {
                            &row.term
                        } else {
                            &row.reading
                        },
                    )
                {
                    continue;
                }
                let route = match (form, j >= direct) {
                    (false, false) => "exact",
                    (true, false) => "form",
                    (false, true) => "spelling",
                    (true, true) => "form spelling",
                };
                entries.push(self.entry(row, route, &[])?)
            }
        }
        Ok(entries)
    }

    pub(crate) fn arabic_lookup(
        &self,
        packs: &[usize],
        term: &str,
        limit: i64,
    ) -> Result<Vec<Entry>> {
        let mut entries: IndexMap<_, _> = self
            .arabic_entries(packs, term, limit, false)?
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect();
        let mut paths: HashMap<String, (usize, Vec<Vec<String>>)> = HashMap::new();
        let mut cache = HashMap::new();
        let mut frontier = vec![(term.to_owned(), Vec::<String>::new(), Rules::new(), false)];
        let mut seen = HashMap::from([((term.to_owned(), Rules::new()), 0)]);
        for depth in 1..=3 {
            let mut next = vec![];
            let mut queued = HashMap::new();
            for (candidate, parent, inherited, recovered) in frontier {
                for &i in packs {
                    let pack = &self.packs[i];
                    let modern = pack.value("form_metadata_version") == "1";
                    let mut sql=if modern {"SELECT target,labels,rules,reading_key,key FROM forms WHERE key=?1 OR reading_key=?1"}else{"SELECT target,labels,'','',key FROM forms WHERE key=?1"}.to_owned();
                    let mut params = vec![candidate.clone()];
                    if pack.value("arabic_alias_version") == "1" {
                        sql.push_str(
                            " OR rowid IN (SELECT form_id FROM arabic_forms WHERE alias=?2)",
                        );
                        params.push(spelling(&candidate));
                    }
                    sql.push_str(" LIMIT 64");
                    let mut stmt = self.databases[i].prepare_cached(&sql)?;
                    let mut rows = stmt.query(rusqlite::params_from_iter(params))?;
                    while let Some(row) = rows.next()? {
                        let key = row.get_ref(4)?.as_str()?;
                        let reading = row.get_ref(3)?.as_str()?;
                        if !compatible(&candidate, if reading.is_empty() { key } else { reading }) {
                            continue;
                        }
                        let recovered = recovered || candidate != key && candidate != reading;
                        let target: String = row.get(0)?;
                        let mut labels: Vec<String> =
                            serde_json::from_str(row.get_ref(1)?.as_str()?)?;
                        if labels.is_empty() {
                            labels.push("inflected form".into())
                        }
                        let mut rules = rules(row.get_ref(2)?.as_str()?, &labels);
                        if rules.is_empty() {
                            rules = inherited.clone()
                        } else if !inherited.is_empty() && inherited.is_disjoint(&rules) {
                            continue;
                        }
                        let state = (target.clone(), rules.clone());
                        if seen.get(&state).map_or(seen.len() >= 128, |d| *d < depth) {
                            continue;
                        }
                        seen.insert(state.clone(), depth);
                        if !cache.contains_key(&target) {
                            cache.insert(
                                target.clone(),
                                self.arabic_entries(packs, &target, limit, true)?,
                            );
                        }
                        let mut path = parent.clone();
                        path.extend(labels);
                        let mut found = false;
                        for e in &cache[&target] {
                            if !rules.is_empty()
                                && !e.rules.is_empty()
                                && !e.rules.iter().any(|r| rules.contains(r))
                            {
                                continue;
                            }
                            found = true;
                            let entry = entries.entry(e.id.clone()).or_insert_with(|| {
                                let mut value = e.clone();
                                if recovered {
                                    value.route = "form spelling".into()
                                }
                                value
                            });
                            if !entry.route.starts_with("form") {
                                continue;
                            }
                            let (first, alternatives) =
                                paths.entry(e.id.clone()).or_insert_with(|| (depth, vec![]));
                            if *first == depth
                                && alternatives.len() < 8
                                && !alternatives.contains(&path)
                            {
                                alternatives.push(path.clone())
                            }
                        }
                        // A matching headword ends this branch even if it is also a homographic form.
                        let pending = queued.entry(state).or_insert_with(HashSet::new);
                        if !found && pending.len() < 8 && pending.insert(path.clone()) {
                            next.push((target, path, rules, recovered))
                        }
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        for (id, (_, mut alternatives)) in paths {
            entries[&id].inflection = if alternatives.len() == 1 {
                alternatives.pop().unwrap()
            } else {
                vec![alternatives
                    .iter()
                    .map(|p| p.join(" · "))
                    .collect::<Vec<_>>()
                    .join(" OR ")]
            };
        }
        let mut result: Vec<_> = entries.into_values().take(limit as usize).collect();
        self.attach_metadata(&mut result, "ar")?;
        Ok(result)
    }
}
