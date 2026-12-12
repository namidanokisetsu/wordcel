use crate::{
    deconjugator::{Deconjugator, Form},
    inventory::Library,
    lookup::Entry,
    Result,
};
use indexmap::{IndexMap, IndexSet};
use std::collections::{HashMap, HashSet};

fn compatible(form: &Form, entry: &Entry) -> bool {
    let Some(tag) = form.tags.last().map(String::as_str) else {
        return false;
    };
    if tag.starts_with("stem-") || tag == "topic-condition" {
        return false;
    }
    if entry.rules.is_empty() && matches!(tag, "exp" | "uninflectable") {
        return true;
    }
    let family = if tag.starts_with("v5") {
        "v5"
    } else if tag.starts_with("vs") {
        "vs"
    } else {
        tag
    };
    entry.rules.iter().any(|r| {
        r == tag
            || r == family
            || matches!((family, r.as_str()), ("v1", "v1-s") | ("adj-i", "adj-ix"))
    })
}

fn labels(form: &Form) -> Vec<String> {
    form.process
        .iter()
        .rev()
        .map(String::as_str)
        .filter(|s| !s.is_empty() && !s.starts_with('('))
        .map(|s| match s {
            "teiru" | "teru (teiru)" | "teoru" | "toru (teoru)" => "progressive",
            _ => s,
        })
        .collect::<IndexSet<_>>()
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn priority(group: &[(Entry, usize)], prefix: &str, prefer_spelling: bool) -> (f64, bool) {
    let cost = group.iter().map(|(_, c)| *c).min().unwrap();
    let mut ranks: IndexMap<&str, f64> = IndexMap::new();
    for (entry, _) in group {
        for frequency in &entry.frequencies {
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
    }
    let mut score = -(cost as f64);
    if let Some(min) = ranks.values().copied().reduce(f64::min) {
        let rank = min * (ranks.len() as f64 / ranks.values().map(|n| min / n).sum::<f64>());
        if rank < 999_999. {
            score += 10. * (1. - rank.max(1.).ln() / 999_999f64.ln())
        }
    }
    (
        score,
        prefer_spelling && cost == 0 && group[0].0.term == prefix,
    )
}

pub fn search(
    library: &Library,
    rules: &Deconjugator,
    text: &str,
    max_length: usize,
    full_only: bool,
    prefer_spelling: bool,
) -> Result<(Vec<Entry>, usize)> {
    let mut offsets: Vec<_> = text.char_indices().map(|(i, _)| i).collect();
    let length = offsets.len();
    offsets.push(text.len());
    let mut cache: HashMap<String, Vec<Entry>> = HashMap::new();
    let mut lookup = |surface: &str| -> Result<Vec<Entry>> {
        if let Some(entries) = cache.get(surface) {
            return Ok(entries.clone());
        }
        let entries = library.lookup(surface, "ja", None, None, true)?;
        cache.insert(surface.into(), entries.clone());
        Ok(entries)
    };
    let full = full_only || length > max_length && !lookup(text)?.is_empty();
    let lengths = if full {
        length..=length
    } else {
        1..=length.min(max_length)
    };
    for n in lengths.rev() {
        let prefix = &text[..offsets[n]];
        let mut results: IndexMap<String, (Entry, usize)> = lookup(prefix)?
            .into_iter()
            .map(|e| {
                let cost = e.inflection.len();
                (e.id.clone(), (e, cost))
            })
            .collect();
        let direct = results.values().any(|(_, cost)| *cost == 0);
        let mut forms: Vec<_> = rules
            .deconjugate(prefix)
            .into_iter()
            .filter(|f| f.text != prefix)
            .collect();
        forms.sort_by(|a, b| {
            (a.process.len(), &a.text, &a.tags).cmp(&(b.process.len(), &b.text, &b.tags))
        });
        for form in forms {
            for mut entry in lookup(&form.text)? {
                if !compatible(&form, &entry) {
                    continue;
                }
                let cost = form.process.len();
                if results
                    .get(&entry.id)
                    .is_some_and(|(_, prev)| *prev <= cost)
                {
                    continue;
                }
                entry.route = "inflected".into();
                entry.inflection = labels(&form);
                results.insert(entry.id.clone(), (entry, cost));
            }
        }
        if results.is_empty() {
            continue;
        }
        let mut groups = IndexMap::<_, Vec<_>>::new();
        for (mut entry, cost) in results.into_values() {
            entry.lookup_length = n;
            groups
                .entry((entry.term.clone(), entry.reading.clone()))
                .or_default()
                .push((entry, cost));
        }
        let mut ranked: Vec<_> = groups
            .into_values()
            .map(|group| (priority(&group, prefix, prefer_spelling), group))
            .collect();
        ranked.sort_by(|(a, _), (b, _)| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut remaining = 60usize.saturating_sub(ranked.len());
        let mut entries: Vec<_> = ranked
            .into_iter()
            .take(60)
            .flat_map(|(_, group)| group.into_iter().map(|(e, _)| e))
            .collect();
        if !full_only && direct && remaining > 0 {
            let mut seen: HashSet<_> = entries.iter().map(|e| e.id.clone()).collect();
            for end in (1..=n.saturating_sub(1).min(max_length)).rev() {
                let mut shorter = IndexMap::<_, Vec<_>>::new();
                for mut entry in lookup(&text[..offsets[end]])? {
                    if seen.insert(entry.id.clone()) {
                        entry.lookup_length = end;
                        shorter
                            .entry((entry.term.clone(), entry.reading.clone()))
                            .or_default()
                            .push(entry);
                    }
                }
                let count = shorter.len().min(remaining);
                entries.extend(shorter.into_values().take(count).flatten());
                remaining -= count;
                if remaining == 0 {
                    break;
                }
            }
        }
        return Ok((entries, n));
    }
    Ok((vec![], 0))
}
