use super::{escape, Entry};
use indexmap::IndexSet;
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn frequency<'a>(entries: impl Iterator<Item = &'a Entry> + Clone) -> Option<String> {
    let rank = crate::lookup::harmonic_rank(entries.clone())?;
    let mut detail = IndexSet::new();
    for frequency in entries.flat_map(|e| &e.frequencies) {
        let mut label = frequency.label.clone();
        if let Some(n) = frequency.rank {
            if label.is_empty() {
                label = n.to_string()
            }
            if frequency.mode == "rank-based"
                && label
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '.' | ','))
            {
                label.insert(0, '#');
            }
        }
        detail.insert(format!("{}: {label}", frequency.source));
    }
    let digits = format!("{:.0}", rank.round_ties_even().max(1.));
    let mut number = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            number.push(',')
        }
        number.push(c);
    }
    Some(format!(
        "<span class=\"frequency\" title=\"{}\">#{number}</span>",
        escape(&detail.into_iter().collect::<Vec<_>>().join("; "))
    ))
}

fn options(step: &str) -> IndexSet<&str> {
    let mut depth = 0;
    let mut inner = step;
    if step.contains(" OR ") && step.starts_with('(') && step.ends_with(')') {
        for (i, c) in step.char_indices() {
            depth += match c {
                '(' => 1,
                ')' => -1,
                _ => 0,
            };
            if depth == 0 {
                if i + 1 == step.len() {
                    inner = &step[1..i]
                }
                break;
            }
        }
    }
    inner
        .split(" OR ")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

pub(super) fn inflections<'a>(entries: impl Iterator<Item = &'a Entry>) -> String {
    static NOTES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\([^)]*\)").unwrap());
    let mut labels = IndexSet::new();
    let mut variants = IndexSet::new();
    let mut compact = false;
    for entry in entries {
        let mut chain = vec![String::new()];
        for step in &entry.inflection {
            let cleaned = if entry.language == "ja" {
                NOTES
                    .replace_all(step, |caps: &regex::Captures| {
                        if caps[0].contains(" OR ") {
                            caps[0].to_owned()
                        } else {
                            String::new()
                        }
                    })
                    .into_owned()
            } else {
                step.clone()
            };
            let label = cleaned.trim();
            if label.is_empty() || label.starts_with("stem-") {
                continue;
            }
            labels.insert(label.to_owned());
            let choices = options(label);
            // Imported labels can contain arbitrarily many alternatives.
            if compact || chain.len().saturating_mul(choices.len()) > 4096 {
                compact = true;
                continue;
            }
            chain = chain
                .iter()
                .flat_map(|prefix| {
                    choices.iter().map(move |choice| {
                        if prefix.is_empty() {
                            choice.to_string()
                        } else {
                            format!("{prefix} · {choice}")
                        }
                    })
                })
                .collect();
        }
        variants.extend(chain.into_iter().filter(|v| !v.is_empty()));
    }
    if labels.is_empty() {
        return String::new();
    }
    if compact || variants.len() <= 1 {
        return format!(
            "<p class=\"metadata grammar\">{}</p>",
            escape(&labels.into_iter().collect::<Vec<_>>().join(" · "))
        );
    }
    let mut summary = vec![];
    for feature in [
        "past",
        "non-past",
        "present",
        "future",
        "singular",
        "dual",
        "plural",
        "definite",
        "indefinite",
        "locative",
        "accusative",
        "dative",
        "genitive",
        "ablative",
        "instrumental",
    ] {
        if variants.iter().all(|v| {
            v.split(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_'))
                .any(|s| s == feature)
        }) {
            summary.push(feature.to_owned());
        }
    }
    summary.push(format!("{} forms", variants.len()));
    let body = variants
        .into_iter()
        .map(|v| format!("<li>{}</li>", escape(&v)))
        .collect::<String>();
    format!(
        "<details class=\"metadata grammar\"><summary>{}</summary><ol>{body}</ol></details>",
        summary.join(" · ")
    )
}
