use super::{escape, Entry};
use crate::lookup::Frequency;
use indexmap::IndexSet;
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn frequency<'a>(
    frequencies: impl Iterator<Item = &'a Frequency> + Clone,
    bars: bool,
) -> Option<String> {
    let rank = crate::lookup::harmonic_frequency_rank(frequencies.clone())?;
    let mut detail = IndexSet::new();
    for frequency in frequencies {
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
    if bars {
        let (tier, label) = match rank {
            r if r <= 1500. => (1, "Very common"),
            r if r <= 6000. => (2, "Common"),
            r if r <= 20000. => (3, "Less common"),
            _ => (4, "Rare in corpus"),
        };
        let filled = r#"<i class="on"></i>"#.repeat(5 - tier);
        let empty = "<i></i>".repeat(tier - 1);
        let detail = detail.into_iter().collect::<Vec<_>>().join("; ");
        return Some(format!(
            r#"<span class="freq-dots tier-{tier}" role="img" aria-label="{label}" title="{label} · #{number} · {}">{filled}{empty}</span>"#,
            escape(&detail)
        ));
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
    let entries: Vec<_> = entries.collect();
    if let Some(html) = turkish_chains(&entries) {
        return html;
    }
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

fn turkish_chains(entries: &[&Entry]) -> Option<String> {
    let mut chains = IndexSet::new();
    for entry in entries.iter().filter(|e| e.language == "tr") {
        let head = entry.term.split_whitespace().last().unwrap_or(&entry.term);
        for reading in &entry.morphology {
            let steps = crate::turkish::grammar_steps(reading);
            if steps.is_empty() {
                continue;
            }
            let mut row = String::new();
            if crate::lookup::key(head, "tr") != crate::lookup::key(&reading.lemma, "tr") {
                row.push_str(&format!(
                    "<span class=\"tr-grammar-tag\"><b>{}</b> root</span>",
                    escape(&reading.lemma)
                ));
            }
            for (surface, label) in steps {
                let display = match label {
                    "my" => "1sg possessive",
                    "your" => "2sg possessive",
                    "our" => "1pl possessive",
                    "your (plural)" => "2pl possessive",
                    other => other,
                };
                let surface = if surface.is_empty() {
                    String::new()
                } else {
                    format!("<b>-{}</b> ", escape(surface))
                };
                row.push_str(&format!(
                    "<span class=\"tr-grammar-tag\" title=\"{}\">{surface}{}</span>",
                    escape(label),
                    escape(display)
                ));
            }
            chains.insert(row);
        }
    }
    let mut chains = chains.into_iter();
    let first = chains.next()?;
    let count = chains.len();
    let primary = format!("<span class=\"tr-chain\">{first}</span>");
    if count == 0 {
        return Some(format!(
            "<div class=\"metadata grammar tr-grammar\">{primary}</div>"
        ));
    }
    let alternatives = chains
        .map(|chain| format!("<li class=\"tr-chain\">{chain}</li>"))
        .collect::<String>();
    let label = if count == 1 { "reading" } else { "readings" };
    Some(format!("<details class=\"metadata grammar tr-grammar\"><summary>{primary}<span class=\"tr-readings\">+{count} {label}</span></summary><ol class=\"tr-alternatives\">{alternatives}</ol></details>"))
}

#[test]
fn turkish_readings_keep_the_preferred_chain_and_separate_alternatives() {
    let reading = |formatted: &str| {
        crate::turkish::Analysis::from(zeyrek_core::Parse {
            word: "kitaplarını".into(),
            lemma: "kitap".into(),
            pos: "Noun".into(),
            morphemes: vec![],
            formatted: formatted.into(),
        })
    };
    let preferred = reading("[kitap:Noun] kitap:Noun+lar:A3pl+ı:P3sg+nı:Acc");
    let alternative = reading("[kitap:Noun] kitap:Noun+A3sg+ları:P3pl+nı:Acc");
    let entry = Entry {
        id: "fixture".into(),
        term: "kitap".into(),
        reading: String::new(),
        source: "fixture".into(),
        language: "tr".into(),
        definitions: vec![],
        rules: vec![],
        route: "form".into(),
        frequencies: vec![],
        inflection: vec!["imported form".into()],
        pitches: vec![],
        morphology: vec![preferred.clone(), alternative, preferred],
        lookup_length: 0,
    };
    let html = inflections([&entry, &entry].into_iter());
    let (main, other) = html.split_once("</summary>").unwrap();
    assert!(main.contains("<b>-lar</b> plural"));
    assert!(main.contains("<b>-ı</b> 3sg possessive"));
    assert!(main.contains("+1 reading"));
    assert!(!main.contains("3pl possessive"));
    assert_eq!(other.matches("<li class=\"tr-chain\">").count(), 1);
    assert!(other.contains("<b>-ları</b> 3pl possessive"));
}
