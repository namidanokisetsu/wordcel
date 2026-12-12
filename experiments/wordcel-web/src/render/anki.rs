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

pub struct Note<'a> {
    pub expression: String,
    entries: Vec<&'a Entry>,
}

impl<'a> Note<'a> {
    pub fn new(entries: &'a [Entry], group: usize) -> Option<Self> {
        let groups = groups(entries);
        let ((word, _), sources) = groups.get_index(group)?;
        Some(Self {
            expression: field(word),
            entries: sources.values().flatten().copied().collect(),
        })
    }

    pub fn values(
        &self,
        sentence: &str,
        encountered: &str,
        selection: &str,
        translation: &str,
        want: impl Fn(&str) -> bool,
    ) -> Value {
        let entries = &self.entries;
        let first = entries[0];
        let mut data = json!({"expression":self.expression});
        for (key, value) in [
            ("reading", first.reading.as_str()),
            ("dictionary_term", &first.term),
            (
                "encountered_form",
                if encountered.is_empty() {
                    &first.term
                } else {
                    encountered
                },
            ),
            ("source", &first.source),
            ("language", &first.language),
        ] {
            if want(key) {
                data[key] = field(value).into();
            }
        }
        for (key, value) in [
            ("sentence", sentence),
            ("popup-selection-text", selection),
            ("sentence_translation", translation),
        ] {
            if want(key) {
                data[key] = lines(value).into();
            }
        }
        let aligned = |s: &str| {
            format!(
                r#"<div class="wordcel-glossary" style="text-align:left;line-height:1.5">{s}</div>"#
            )
        };
        let full = want("glossary");
        if full || want("glossary-first") {
            let mut all = String::new();
            for (i, e) in entries.iter().enumerate() {
                let gloss = glossary(e);
                if i == 0 && want("glossary-first") {
                    data["glossary-first"] = aligned(&gloss).into();
                }
                if !full {
                    break;
                }
                write!(all,r#"<div style="margin:0 0 .5em"><div style="font-size:.75em;font-weight:normal;opacity:.65">{}</div>{gloss}</div>"#,field(&e.source)).unwrap();
            }
            if full {
                data["glossary"] = aligned(&all).into();
            }
        }
        if want("frequency") {
            data["frequency"] = crate::lookup::harmonic_rank(entries.iter().copied())
                .map(|r| r.round_ties_even().max(1.).to_string())
                .unwrap_or_default()
                .into();
        }
        if want("pitch_positions") || want("pitch_categories") {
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

            data["pitch_positions"] = positions
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
                .into();
            data["pitch_categories"] = categories.into_iter().collect::<Vec<_>>().join(", ").into();
        }
        data
    }
}
