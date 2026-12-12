use super::*;
use indexmap::IndexSet;
use serde_json::json;

pub fn expressions(entries: &[Entry]) -> Vec<String> {
    groups(entries)
        .keys()
        .map(|(word, _)| field(word))
        .collect()
}

pub fn picture(filename: &str) -> String {
    format!(r#"<img src="{}">"#, field(filename))
}
pub(super) fn field(s: &str) -> String {
    escape(s).replace('\'', "&#x27;")
}
fn lines(s: &str) -> String {
    field(s).replace('\n', "<br>")
}
mod gloss;

pub fn embed_images(
    values: &mut Value,
    mut upload: impl FnMut(&str) -> crate::Result<Option<String>>,
) -> crate::Result<bool> {
    use std::{collections::HashMap, sync::LazyLock};
    static IMAGE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"<img src="(wordcel-image:/[^"]+)"[^>]*>"#).unwrap());
    let mut names = HashMap::new();
    for key in ["glossary", "glossary-first"] {
        let Some(html) = values[key]
            .as_str()
            .filter(|s| s.contains("wordcel-image:/"))
        else {
            continue;
        };
        let mut result = String::new();
        let mut offset = 0;
        for captures in IMAGE.captures_iter(html) {
            let tag = captures.get(0).unwrap();
            let uri = captures.get(1).unwrap();
            result.push_str(&html[offset..tag.start()]);
            if !names.contains_key(uri.as_str()) {
                names.insert(uri.as_str().to_owned(), upload(uri.as_str())?);
            }
            if let Some(name) = &names[uri.as_str()] {
                result.push_str(&html[tag.start()..uri.start()]);
                result.push_str(&field(name));
                result.push_str(&html[uri.end()..tag.end()]);
            }
            offset = tag.end();
        }
        result.push_str(&html[offset..]);
        values[key] = result.into();
    }
    Ok(names.values().any(Option::is_some))
}

#[test]
fn shared_glossary_images_upload_once() -> crate::Result<()> {
    let image = r#"<img src="wordcel-image:/one" width="32">"#;
    let mut values = json!({"glossary-first":image, "glossary":format!(r#"{image}<img src="wordcel-image:/missing">"#)});
    let mut uploads = 0;
    assert!(embed_images(&mut values, |uri| {
        uploads += 1;
        Ok((uri == "wordcel-image:/one").then(|| "a&b.png".into()))
    })?);
    assert_eq!(uploads, 2);
    assert_eq!(values["glossary"], r#"<img src="a&amp;b.png" width="32">"#);
    assert_eq!(values["glossary"], values["glossary-first"]);
    Ok(())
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

    pub fn matches_recording(&self, term: &str, reading: &str) -> bool {
        self.entries[0].term == term && self.entries[0].reading == reading
    }
    pub fn kanji_details(&self, rows: &[Value]) -> String {
        let entry = self.entries[0];
        if entry.language != "ja" {
            return String::new();
        }
        let mut html = String::new();
        for c in entry.term.chars().collect::<IndexSet<_>>() {
            let character = c.to_string();
            let mut matching = rows
                .iter()
                .filter(|row| row["character"] == character)
                .peekable();
            if matching.peek().is_none() {
                continue;
            }
            write!(html,r#"<div class="kanji-detail" style="display:flex;gap:1em;text-align:left;border-left:2px solid currentColor;padding-left:1em;margin:1em 0"><div class="kanji-character" style="font-size:2.5em">{}</div><div class="kanji-content">"#,field(&character)).unwrap();
            for row in matching {
                kanji_entry(&mut html, row);
            }
            html.push_str("</div></div>");
        }
        if html.is_empty() {
            html
        } else {
            format!(r#"<div class="kanji-details">{html}</div>"#)
        }
    }

    pub fn sentence_readings(
        &self,
        mut rest: &str,
        library: Option<&crate::inventory::Library>,
    ) -> crate::Result<String> {
        let kanji = |c: char| matches!(c as u32,0x3400..=0x9fff|0x20000..=0x323af);
        let mut output = String::new();
        let packs = library.map(|db| db.active("ja", None)).unwrap_or_default();
        while let Some(c) = rest.chars().next() {
            let mut base = "";
            let mut reading = String::new();
            if let Some(entry) = self
                .entries
                .iter()
                .filter(|e| e.language == "ja" && !e.term.is_empty() && rest.starts_with(&e.term))
                .min_by_key(|e| std::cmp::Reverse(e.term.len()))
            {
                base = &rest[..entry.term.len()];
                reading.clone_from(&entry.reading);
            }
            if let Some(db) = library.filter(|_| kanji(c) && !packs.is_empty()) {
                let prefixes: Vec<_> = rest
                    .char_indices()
                    .take(25)
                    .map(|(i, c)| &rest[..i + c.len_utf8()])
                    .filter(|s| s.len() > base.len())
                    .collect();
                if !prefixes.is_empty() {
                    // Filter absent prefixes in one indexed query per pack. Preserve lookup ranking for homographs.
                    let keys: Vec<_> = prefixes
                        .iter()
                        .map(|p| crate::lookup::key(p, "ja"))
                        .collect();
                    let sql = format!(
                        "SELECT DISTINCT term FROM terms WHERE key IN ({})",
                        vec!["?"; keys.len()].join(",")
                    );
                    let mut found = HashSet::new();
                    for &i in &packs {
                        let mut stmt = db.databases[i].prepare_cached(&sql)?;
                        for row in stmt.query_map(rusqlite::params_from_iter(&keys), |r| {
                            r.get::<_, String>(0)
                        })? {
                            found.insert(row?);
                        }
                    }
                    for prefix in prefixes.into_iter().rev().filter(|s| found.contains(*s)) {
                        if let Some(e) = db
                            .lookup(prefix, "ja", None, Some(1), false)?
                            .first()
                            .filter(|e| e.term == prefix)
                        {
                            base = prefix;
                            reading.clone_from(&e.reading);
                            break;
                        }
                    }
                }
            }
            if base.is_empty() {
                base = &rest[..c.len_utf8()];
            }
            if !reading.is_empty() && reading != base && base.chars().any(kanji) {
                write!(output, " {}[{}]", field(base), field(&reading)).unwrap();
            } else {
                output.push_str(&field(base))
            }
            rest = &rest[base.len()..];
        }
        Ok(output.replace('\n', "<br>"))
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
            let mut converter = gloss::Gloss::default();
            let mut all = String::new();
            for (i, e) in entries.iter().enumerate() {
                let gloss = converter.entry(e);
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
        if want("pitch") {
            let rows: IndexSet<_> = entries
                .iter()
                .flat_map(|e| &e.pitches)
                .filter_map(pitch::card)
                .collect();
            let text = rows.into_iter().collect::<Vec<_>>().join(" · ");
            data["pitch"] = if text.is_empty() {
                text
            } else {
                format!(r#"<p style="margin:0"><small>{text}</small></p>"#)
            }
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

fn kanji_entry(out: &mut String, row: &Value) {
    let joined = |key: &str| {
        row[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(field)
            .collect::<Vec<_>>()
            .join(" · ")
    };
    if let Some(source) = row["source"].as_str().filter(|s| !s.is_empty()) {
        write!(
            out,
            r#"<p style="margin:0 0 1px"><small>{}</small></p>"#,
            field(source)
        )
        .unwrap();
    }
    let meanings = joined("meanings");
    if !meanings.is_empty() {
        write!(out, r#"<p style="margin:0 0 1px">{meanings}</p>"#).unwrap();
    }
    for (label, key) in [("音", "onyomi"), ("訓", "kunyomi")] {
        let readings = joined(key);
        if !readings.is_empty() {
            write!(out,r#"<p style="margin:0"><small>{label}</small> <span style="color:inherit">{readings}</span></p>"#).unwrap();
        }
    }
    let mut stats = Vec::new();
    for pair in row["stats"].as_array().into_iter().flatten() {
        let Some(key) = pair[0].as_str() else {
            continue;
        };
        let mut add = |name: &str, value: &Value| {
            let text = kanji_text(value);
            if !text.is_empty() {
                stats.push(format!("{} {text}", field(name)))
            }
        };
        if let Some(fields) = pair[1].as_object() {
            for (subkey, value) in fields {
                add(&format!("{key}: {subkey}"), value)
            }
            continue;
        }
        let name = match key {
            "strokes" | "stroke_count" | "stroke-count" => "Strokes",
            "grade" => "Grade",
            "jlpt" => "JLPT",
            "freq" | "frequency" => "Frequency",
            "radical" => "Radical",
            "ucs" | "unicode" => "Unicode",
            name => name,
        };
        add(name, &pair[1]);
    }
    let stats = stats.join(" · ");
    for line in [stats, joined("tags")] {
        if !line.is_empty() {
            write!(out, r#"<p style="margin:2px 0"><small>{line}</small></p>"#).unwrap();
        }
    }
    for (key, label, prefix, separator) in [
        ("components", "Parts", " ", " · "),
        ("examples", "Examples", "<br>", "<br>"),
    ] {
        let values = row[key]
            .as_array()
            .into_iter()
            .flatten()
            .map(|value| {
                if !value.is_object() {
                    return kanji_text(value);
                }
                let example = key == "examples";
                let mut item = format!(
                    "<b>{}</b>",
                    kanji_text(&value[if example { "w" } else { "c" }])
                );
                let reading = kanji_text(&value["r"]);
                if example && !reading.is_empty() {
                    write!(item, r#" <span style="color:inherit">{reading}</span>"#).unwrap();
                }
                let meaning = kanji_text(&value["m"]);
                if !meaning.is_empty() {
                    write!(item, " {meaning}").unwrap();
                }
                item
            })
            .collect::<Vec<_>>();
        if !values.is_empty() {
            write!(
                out,
                r#"<p style="margin:5px 0 2px"><small>{label}</small>{prefix}{}</p>"#,
                values.join(separator)
            )
            .unwrap();
        }
    }
}

fn kanji_text(value: &Value) -> String {
    match value {
        Value::String(s) => field(s),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

#[test]
fn export_kanji_details() {
    let mut out = String::new();
    kanji_entry(
        &mut out,
        &json!({"stats":[["strokes",11],["dict",{"id":2}]],
        "examples":[{"w":"猫","r":"ねこ","m":"<cat>"}],"components":[{"c":"苗","m":"seedling"},"犬"]}),
    );
    assert!(out.contains("Strokes 11 · dict: id 2"));
    assert!(out.contains("<b>苗</b> seedling · 犬"));
    assert!(out.contains(r#"<b>猫</b> <span style="color:inherit">ねこ</span> &lt;cat&gt;"#));
}
