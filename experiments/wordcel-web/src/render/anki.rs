use super::*;
use indexmap::IndexSet;
use serde_json::json;

fn field(s: &str) -> String {
    escape(s).replace('\'', "&#x27;")
}
fn lines(s: &str) -> String {
    field(s).replace('\n', "<br>")
}
fn glossary(entry: &Entry) -> String {
    let mut out = String::new();
    for d in &entry.definitions {
        let mut gloss = String::new();
        if let Some(text) = d.as_str().or_else(|| {
            if d["type"] == "text" {
                d["text"].as_str()
            } else {
                None
            }
        }) {
            gloss = text
                .trim()
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
        } else if d["type"] == "structured-content" {
            content(d, &mut gloss, "", &mut HashSet::new());
        }
        if !gloss.is_empty() {
            write!(out, "<div>{gloss}</div>").unwrap();
        }
    }
    out
}

pub fn values(
    entries: &[Entry],
    group: usize,
    sentence: &str,
    encountered: &str,
    selection: &str,
    translation: &str,
) -> Option<Value> {
    let groups = groups(entries);
    let ((word, _), sources) = groups.get_index(group)?;
    let entries: Vec<_> = sources.values().flatten().copied().collect();
    let first = entries[0];
    let mut all = String::new();
    let mut single = String::new();
    for (i, e) in entries.iter().enumerate() {
        let gloss = glossary(e);
        if i == 0 {
            single = gloss.clone();
        }
        write!(all,r#"<div style="margin:0 0 .5em"><div style="font-size:.75em;font-weight:normal;opacity:.65">{}</div>{gloss}</div>"#,field(&e.source)).unwrap();
    }
    let aligned = |s: String| {
        format!(
            r#"<div class="wordcel-glossary" style="text-align:left;line-height:1.5">{s}</div>"#
        )
    };
    let frequency = crate::lookup::harmonic_rank(entries.iter().copied())
        .map(|r| r.round_ties_even().max(1.).to_string())
        .unwrap_or_default();
    let positions: IndexSet<_> = entries
        .iter()
        .flat_map(|e| &e.pitches)
        .filter(|p| p["reading"] == first.reading)
        .filter_map(|p| p["position"].as_u64())
        .collect();
    let n = pitch::morae(&first.reading).len() as u64;
    let categories: IndexSet<_> = positions
        .iter()
        .map(|&v| match v {
            0 => "heiban",
            1 => "atamadaka",
            x if x == n => "odaka",
            _ => "nakadaka",
        })
        .collect();
    Some(
        json!({"expression":field(word),"reading":field(&first.reading),"dictionary_term":field(&first.term),
 "encountered_form":field(if encountered.is_empty(){&first.term}else{encountered}),
 "source":field(&first.source),"language":field(&first.language),"sentence":lines(sentence),
 "popup-selection-text":lines(selection),"sentence_translation":lines(translation),
 "glossary":aligned(all),"glossary-first":aligned(single),"frequency":frequency,
 "pitch_positions":positions.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "),
 "pitch_categories":categories.into_iter().collect::<Vec<_>>().join(", ")}),
    )
}
