mod metadata;
mod pitch;
mod tags;
use crate::{lookup::Entry, search::SearchResult};
use indexmap::IndexMap;
use serde_json::Value;
use std::{collections::HashSet, fmt::Write};
use unicode_normalization::UnicodeNormalization;

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn direction(text: &str) -> &'static str {
    for c in text.chars().filter(|c| crate::language::letter(*c)) {
        return if matches!(c as u32, 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff) {
            "rtl"
        } else {
            "ltr"
        };
    }
    "ltr"
}

fn tag_is_example(node: &Value) -> bool {
    node["tag"] == "div"
        && node["style"]["fontSize"] == "0.9em"
        && node["style"]["marginTop"] == "0.1em"
}

fn display_heading<'a>(language: &str, word: &'a str, reading: &'a str) -> (&'a str, &'a str) {
    if language == "ru"
        && !reading.is_empty()
        && reading
            .chars()
            .filter(|c| *c != '\u{301}')
            .nfc()
            .eq(word.nfc())
    {
        (reading, "")
    } else {
        (word, reading)
    }
}

fn flush_labels(labels: &mut indexmap::IndexSet<&str>, topics: bool, out: &mut String) {
    if !labels.is_empty() {
        let text = escape(&labels.drain(..).collect::<Vec<_>>().join(" · "));
        let (class, text) = if topics {
            ("grammar-label topic-label", text)
        } else {
            ("grammar-label", format!("[{text}]"))
        };
        write!(out, r#"<span class="{class}">{text}</span>"#).unwrap();
    }
}

fn children_html(
    children: &[Value],
    skip: &[usize],
    out: &mut String,
    owner: &str,
    images: &mut HashSet<String>,
    compact_labels: bool,
) {
    let mut labels = indexmap::IndexSet::new();
    let mut topics = false;
    for (i, child) in children.iter().enumerate() {
        if skip.contains(&i) {
            continue;
        }
        if !compact_labels
            && child["data"]["content"] == "tag"
            && child["data"]["category"] != "partOfSpeech"
        {
            if let Some(label) = child["content"].as_str() {
                let topic = child["data"]["category"] == "topic";
                if topic != topics {
                    flush_labels(&mut labels, topics, out);
                    topics = topic;
                }
                labels.insert(if topic {
                    child["title"]
                        .as_str()
                        .filter(|title| !title.trim().is_empty())
                        .unwrap_or(label)
                } else {
                    label
                });
                continue;
            }
        }
        flush_labels(&mut labels, topics, out);
        content(child, out, owner, images, compact_labels);
    }
    flush_labels(&mut labels, topics, out);
}

// Only emit bounded relative lengths and literal colors. Never interpolate a
// dictionary stylesheet or arbitrary CSS into the popup.
fn example_style(style: &Value, out: &mut String) {
    let mut css = String::new();
    for (field, property) in [
        ("fontSize", "font-size"),
        ("marginTop", "margin-top"),
        ("paddingTop", "padding-top"),
        ("paddingRight", "padding-right"),
        ("paddingBottom", "padding-bottom"),
        ("paddingLeft", "padding-left"),
        ("borderRadius", "border-radius"),
    ] {
        if let Some(size) = style[field]
            .as_str()
            .and_then(|v| v.strip_suffix("em"))
            .and_then(|n| n.parse::<f32>().ok())
            .filter(|n| (0.0..=2.0).contains(n) && (field != "fontSize" || *n >= 0.6))
        {
            write!(css, "{property}:{size}em;").unwrap();
        }
    }
    if let Some(hex) = style["borderColor"]
        .as_str()
        .and_then(|v| v.strip_prefix('#'))
        .filter(|v| v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        write!(css, "border-color:#{hex};").unwrap();
    }
    if !css.is_empty() {
        write!(out, r#" style="{css}""#).unwrap();
    }
}

fn content(
    node: &Value,
    out: &mut String,
    owner: &str,
    images: &mut HashSet<String>,
    compact_labels: bool,
) {
    match node {
        Value::String(s) => out.push_str(&escape(s)),
        Value::Array(children) => children_html(children, &[], out, owner, images, compact_labels),
        Value::Object(_) => {
            if compact_labels
                && node["data"]["content"] == "tag"
                && node["data"]["category"] != "partOfSpeech"
            {
                if let Some(label) = node["content"].as_str() {
                    write!(out, r#"<span class="usage""#).unwrap();
                    if let Some(title) = node["title"].as_str() {
                        write!(out, r#" title="{}""#, escape(title)).unwrap();
                    }
                    write!(out, ">{}</span> ", escape(label)).unwrap();
                    return;
                }
            }
            for (field, class) in [
                ("posLabel", "part-of-speech inline-pos"),
                ("senseLabel", "usage"),
            ] {
                if let Some(label) = node["data"][field]
                    .as_str()
                    .filter(|label| !label.is_empty())
                {
                    write!(out, r#"<span class="{class}""#).unwrap();
                    if let Some(title) = node["title"].as_str() {
                        write!(out, r#" title="{}""#, escape(title)).unwrap();
                    }
                    write!(out, ">{}</span> ", escape(label)).unwrap();
                    return;
                }
            }
            if node["type"] == "image" || node["tag"] == "img" {
                let uri = node["path"].as_str().unwrap_or("");
                let alt = escape(node["alt"].as_str().unwrap_or(""));
                if uri
                    .strip_prefix("wordcel-image:/")
                    .and_then(|s| s.split_once('/'))
                    .is_some_and(|(stem, _)| stem == owner)
                {
                    images.insert(uri.to_string());
                    write!(out, "<img src=\"{}\" alt=\"{alt}\"", escape(uri)).unwrap();
                    for (field, max) in [("width", 1280), ("height", 4096)] {
                        if let Some(n) = node[field].as_u64().filter(|n| (1..=max).contains(n)) {
                            write!(out, " {field}=\"{n}\"").unwrap();
                        }
                    }
                    out.push('>');
                } else {
                    out.push_str(&alt);
                }
                return;
            }
            if node["type"] == "text" {
                content(&node["text"], out, owner, images, compact_labels);
                return;
            }
            let kind = node["data"]["content"].as_str().unwrap_or("");
            if matches!(kind, "backlink" | "forms-label") {
                return;
            }
            let style = &node["style"];
            let class = match kind {
                "related-words" | "synonyms" | "antonyms" | "references" => "related",
                "sense" if node["data"]["continued"] == "true" => "sense continued",
                "sense" => "sense",
                "reading-heading" => "reading-heading",
                "overview" => "overview",
                "spelling-reference" => "spelling-reference",
                "gloss" => "gloss",
                "glosses" => "glosses",
                "glossary" => "glossary",
                "example-keyword" | "bold-text" => "example-keyword",
                "example-translation" | "example-sentence-b" => "example-translation",
                "example-sentence-a" => "example-original",
                "example-sentence-c" => "example-credit",
                "example-sentence"
                    if node["content"][0]["data"]["content"] == "example-sentence-a" =>
                {
                    "example-pair"
                }
                "example-sentence" => "example-original",
                "examples" if node["content"][0]["data"]["content"] == "example-sentence" => {
                    "example example-card"
                }
                "tags" => "sense-tags",
                "explanation" => "explanation",
                "details-entry-Grammar" => "grammar-section",
                "details-entry-Etymology" => "etymology-section",
                "details-entry-examples" => "examples-section example",
                "tag" if node["data"]["category"] == "partOfSpeech" => "part-of-speech",
                _ if tag_is_example(node) => "example",
                "examples" | "example" => "example",
                "part-of-speech-info" => "part-of-speech",
                "tag" => "grammar-label",
                _ => "",
            };
            let lookup_href = node["href"]
                .as_str()
                .filter(|href| href.starts_with("?query="));
            let tag = match node["tag"].as_str() {
                Some("a") if lookup_href.is_some() => Some("a"),
                Some(
                    t @ ("div" | "span" | "ul" | "ol" | "li" | "ruby" | "rt" | "i" | "b" | "em"
                    | "strong" | "sup" | "sub" | "details" | "summary" | "table" | "tr" | "th"
                    | "td" | "p"),
                ) => Some(t),
                Some("br") => {
                    out.push_str("<br>");
                    return;
                }
                _ => None,
            };
            if let Some(t) = tag {
                write!(out, "<{t}").unwrap();
                if t == "a" {
                    write!(out, r#" href="{}""#, escape(lookup_href.unwrap())).unwrap();
                }
                if !class.is_empty() {
                    write!(out, " class=\"{class}\"").unwrap();
                }
                if let Some(dir @ ("rtl" | "ltr")) = node["dir"].as_str() {
                    write!(out, " dir=\"{dir}\"").unwrap();
                }
                if let Some(lang) = node["lang"].as_str().filter(|code| {
                    !code.is_empty()
                        && code.len() <= 35
                        && code.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                }) {
                    write!(out, r#" lang="{lang}""#).unwrap();
                }
                let italic = kind == "example-sentence-a" || style["fontStyle"] == "italic";
                let weight = match (style["fontWeight"].as_u64(), style["fontWeight"].as_str()) {
                    (Some(600), _) | (_, Some("600")) => Some("600"),
                    (Some(700), _) | (_, Some("700" | "bold")) => Some("bold"),
                    _ if node["data"]["weight"] == "600" => Some("600"),
                    _ => None,
                };
                match (weight, italic) {
                    (Some(weight), true) => {
                        write!(out, r#" style="font-weight:{weight};font-style:italic""#).unwrap()
                    }
                    (Some(weight), false) => {
                        write!(out, r#" style="font-weight:{weight}""#).unwrap()
                    }
                    (None, true) => out.push_str(r#" style="font-style:italic""#),
                    _ if matches!(kind, "examples" | "example-translation") => {
                        example_style(style, out)
                    }
                    _ => {}
                }
                out.push('>');
                if kind == "sense" {
                    if let Some(number) = node["data"]["number"]
                        .as_str()
                        .and_then(|value| value.parse::<u16>().ok())
                    {
                        write!(out, r#"<span class="sense-number">{number}.</span>"#).unwrap();
                    }
                }
            }
            if matches!(kind, "synonyms" | "antonyms") {
                let label = if kind == "synonyms" {
                    "Synonyms"
                } else {
                    "Antonyms"
                };
                write!(out, r#"<p class="source"><small>{label}</small></p>"#).unwrap();
            }
            if class == "grammar-label" {
                out.push('[');
            }
            let children = node["content"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            if children.is_empty() {
                content(&node["content"], out, owner, images, compact_labels);
            } else {
                children_html(children, &[], out, owner, images, compact_labels);
            }
            if class == "grammar-label" {
                out.push(']');
            }
            if let Some(t) = tag {
                write!(out, "</{t}>").unwrap();
            }
        }
        _ => {}
    }
}

fn spelling_overview(definition: &Value) -> bool {
    let node = &definition["content"];
    node["data"]["content"] == "overview"
        && node["content"].as_array().is_some_and(|children| {
            children
                .iter()
                .any(|child| child["data"]["content"] == "spelling-reference")
        })
}

fn definition_section(
    definitions: &[(&str, &Value)],
    entry: Option<&Entry>,
    html: &mut String,
    images: &mut HashSet<String>,
) {
    let senses: Vec<_> = definitions
        .iter()
        .enumerate()
        .filter(|&(_, (_, definition))| {
            !entry.is_some_and(|e| e.language == "tr") || !spelling_overview(definition)
        })
        .collect();
    if senses.is_empty() {
        return;
    }
    let mut body = String::new();
    let mut ends = Vec::with_capacity(definitions.len());
    let mut listed = true;
    html.push_str(r#"<div class="entry-senses">"#);
    let skip = entry.map(|e| tags::heading(e, html)).unwrap_or_default();
    let compact_labels = entry.is_some_and(|e| e.source.starts_with("wty-tr-"));
    for &(i, (owner, definition)) in &senses {
        let start = body.len();
        if i == 0 && !skip.is_empty() {
            if let Some(children) = definition["content"].as_array() {
                children_html(children, &skip, &mut body, owner, images, compact_labels);
            }
        } else {
            content(definition, &mut body, owner, images, compact_labels);
        }
        let fragment = &body[start..];
        listed &= fragment.contains("<ol>")
            || fragment.contains("<ul>")
            || fragment.contains("<ol ")
            || fragment.contains("<ul ");
        ends.push(body.len());
    }
    let list = senses.len() > 1 && !listed;
    if list {
        html.push_str(r#"<ol class="definitions">"#)
    }
    let mut start = 0;
    for ((_, (_, definition)), end) in senses.into_iter().zip(ends) {
        let tag = if list { "li" } else { "div" };
        let class = if !list && !listed {
            r#" class="sense""#
        } else {
            ""
        };
        let dir = definition.as_str().map(direction).unwrap_or("auto");
        write!(html, "<{tag}{class} dir=\"{dir}\">").unwrap();
        if list {
            html.push_str(r#"<div class="meaning">"#)
        }
        html.push_str(&body[start..end]);
        if list {
            html.push_str("</div>")
        }
        write!(html, "</{tag}>").unwrap();
        start = end;
    }
    if list {
        html.push_str("</ol>")
    }
    html.push_str("</div>");
}

fn jmdict_sections(entries: &[&Entry], html: &mut String, images: &mut HashSet<String>) {
    let mut meanings = Vec::new();
    let mut forms = indexmap::IndexSet::new();
    for entry in entries {
        let owner = entry.id.split(':').next().unwrap_or("");
        let mut reading_forms = false;
        for definition in &entry.definitions {
            let children = definition["content"].as_array();
            if let Some((children, index)) = children.and_then(|children| {
                let index = children.iter().position(|child| {
                    child["data"]["content"] == "tag"
                        && child["content"] == "other surface forms and readings"
                })?;
                Some((children, index))
            }) {
                let mut form = String::new();
                children_html(children, &[index], &mut form, owner, images, false);
                if !form.trim().is_empty() {
                    forms.insert(form.trim().to_owned());
                }
                reading_forms = true;
                continue;
            }
            if reading_forms && definition.is_string() {
                forms.insert(escape(definition.as_str().unwrap().trim()));
                continue;
            }
            reading_forms = false;
            if !meanings.iter().any(|(previous, _)| *previous == definition) {
                meanings.push((definition, owner));
            }
        }
    }

    if !meanings.is_empty() {
        let numbered = meanings.len() > 1;
        html.push_str(if numbered {
            r#"<div class="entry-senses"><ol class="definitions jmdict-senses">"#
        } else {
            r#"<div class="entry-senses"><div class="jmdict-senses">"#
        });
        for (definition, owner) in meanings {
            html.push_str(if numbered {
                r#"<li><div class="meaning">"#
            } else {
                r#"<div class="sense">"#
            });
            if let Some(children) = definition["content"].as_array() {
                let omit = children
                    .iter()
                    .enumerate()
                    .filter_map(|(index, child)| {
                        (child["data"]["content"] == "tag"
                            && child["content"]
                                .as_str()
                                .and_then(|label| label.strip_prefix("JMdict Sense #"))
                                .is_some_and(|number| number.parse::<u32>().is_ok()))
                        .then_some(index)
                    })
                    .collect::<Vec<_>>();
                children_html(children, &omit, html, owner, images, false);
            } else {
                content(definition, html, owner, images, false);
            }
            html.push_str(if numbered { "</div></li>" } else { "</div>" });
        }
        html.push_str(if numbered {
            "</ol></div>"
        } else {
            "</div></div>"
        });
    }
    if !forms.is_empty() {
        html.push_str(
            r#"<details class="alternate-forms"><summary>Alternate forms and readings</summary>"#,
        );
        html.push_str(&forms.into_iter().collect::<Vec<_>>().join(" · "));
        html.push_str("</details>");
    }
}

pub fn render<'a>(
    result: &'a SearchResult,
    images: &mut HashSet<String>,
    headword_furigana: bool,
) -> (String, Vec<(&'a str, &'a str)>) {
    let mut html = String::new();
    let groups = groups(&result.entries);
    let mut recordings = Vec::with_capacity(groups.len());
    for ((word, reading), sources) in groups {
        let first = sources[0][0];
        recordings.push((first.term.as_str(), first.reading.as_str()));
        let (word, reading) = display_heading(&result.source, word, reading);
        write!(html, "<section class=\"word-group\" data-group><header class=\"headword\" data-slot=\"headword\"><h2 dir=\"{}\">", direction(word)).unwrap();
        let ruby =
            result.source == "ja" && headword_furigana && !reading.is_empty() && reading != word;
        if ruby {
            write!(
                html,
                "<ruby><span>{}</span><rt>{}</rt></ruby>",
                escape(word),
                escape(reading)
            )
            .unwrap();
        } else {
            html.push_str(&escape(word));
        }
        let turkish = first.language == "tr";
        let frequency = metadata::frequency(sources.values().flatten().flat_map(|entry| &entry.frequencies), turkish);
        if turkish {
            if let Some(bars) = &frequency {
                html.push_str(bars);
            }
        }
        html.push_str("</h2>");
        let pitches: Vec<_> = sources
            .values()
            .flatten()
            .filter(|_| result.source == "ja")
            .flat_map(|e| &e.pitches)
            .collect();
        let mut metadata = indexmap::IndexSet::new();
        if !reading.is_empty() && reading != word {
            metadata.insert(if result.source == "ja" {
                let class = if pitches
                    .iter()
                    .any(|p| p["reading"] == reading && pitch::notation(p).is_some())
                {
                    "pitch-reading"
                } else {
                    "reading"
                };
                format!(r#"<span class="{class}">[{}]</span>"#, escape(reading))
            } else {
                escape(reading)
            });
        }
        metadata.extend(pitches.into_iter().filter_map(pitch::notation));
        if !turkish {
            metadata.extend(frequency);
        }
        if !metadata.is_empty() {
            write!(
                html,
                "<span class=\"metadata\">{}</span>",
                metadata.into_iter().collect::<Vec<_>>().join(" ")
            )
            .unwrap();
        }
        html.push_str(&metadata::inflections(sources.values().flatten().copied()));
        html.push_str("</header><div class=\"dictionaries\" data-slot=\"dictionaries\">");
        for (source, entries) in sources {
            let name = escape(source);
            let jmdict =
                result.source == "ja" && (source == "JMdict" || source.starts_with("JMdict "));
            let title = if source.starts_with("turkdict Enhanced - ") {
                "turkdict"
            } else if jmdict {
                "JMdict"
            } else {
                &name
            };
            write!(html,"<section class=\"dictionary\" data-dictionary=\"{name}\"><details open><summary class=\"source\"><small title=\"{name}\">{title}</small></summary>").unwrap();
            if jmdict {
                jmdict_sections(&entries, &mut html, images);
                html.push_str("</details></section>");
                continue;
            }
            if result.source == "tr" {
                for entry in &entries {
                    if entry.language != "tr" {
                        continue;
                    }
                    let owner = entry.id.split(':').next().unwrap_or("");
                    for reference in entry.definitions.iter().filter(|d| spelling_overview(d)) {
                        content(reference, &mut html, owner, images, false);
                    }
                }
            }
            let chunk = if result.source == "ja" {
                entries.len()
            } else {
                1
            };
            for section in entries.chunks(chunk) {
                let definitions: Vec<_> = section
                    .iter()
                    .flat_map(|e| {
                        let owner = e.id.split(':').next().unwrap_or("");
                        e.definitions.iter().map(move |d| (owner, d))
                    })
                    .collect();
                definition_section(
                    &definitions,
                    (result.source != "ja").then_some(section[0]),
                    &mut html,
                    images,
                );
            }
            html.push_str("</details></section>");
        }
        html.push_str("</div></section>");
    }
    if result.entries.is_empty() {
        // The source is the useful result for passages and unmatched selections.
        if result.kanji.is_empty() && result.analyses.is_empty() && !result.text.trim().is_empty() {
            write!(
                html,
                r#"<p class="lookup-text" dir="auto">{}</p>"#,
                escape(result.text.trim())
            )
            .unwrap();
        }
        if !result.message.is_empty() && result.message != "No entry found." {
            write!(html, "<p>{}</p>", escape(&result.message)).unwrap();
        }
    }
    if !result.suggestions.is_empty() {
        html.push_str("<div class=\"suggestions\">");
        for (i, s) in result.suggestions.iter().enumerate() {
            write!(html, r#"<a href="suggest:{i}">"#).unwrap();
            let preview = result.suggestion_previews.get(i);
            let frequency = preview.and_then(|preview| metadata::frequency(preview.frequencies.iter(), true));
            if let Some(bars) = frequency {
                write!(html, r#"<span class="match-heading"><strong>{}</strong>{bars}</span>"#, escape(s)).unwrap();
            } else {
                write!(html, "<strong>{}</strong>", escape(s)).unwrap();
            }
            if let Some(preview) = preview.filter(|preview| !preview.glosses.is_empty()) {
                write!(
                    html,
                    "<span class=\"match-gloss\">{}</span>",
                    escape(&preview.glosses.join("; "))
                )
                .unwrap();
            }
            html.push_str("</a>");
        }
        html.push_str("</div>");
    }
    (html, recordings)
}

type Groups<'a> = IndexMap<(&'a str, &'a str), IndexMap<&'a String, Vec<&'a Entry>>>;
fn groups(entries: &[Entry]) -> Groups<'_> {
    let mut groups = IndexMap::<_, IndexMap<_, Vec<&Entry>>>::new();
    for e in entries {
        let heading = if e.language == "ar" {
            (crate::arabic::headword(&e.term, &e.reading), "")
        } else {
            (e.term.as_str(), e.reading.as_str())
        };
        groups
            .entry(heading)
            .or_default()
            .entry(&e.source)
            .or_default()
            .push(e);
    }
    groups
}

#[test]
fn topic_tags_use_the_publisher_label() {
    let mut html = String::new();
    content(
        &serde_json::json!({"tag":"div","data":{"content":"tags"},"content":[
            {"tag":"span","title":"biology","data":{"content":"tag","category":"topic"},"content":"biol"},
            {"tag":"span","title":"botany","data":{"content":"tag","category":"topic"},"content":"🌿"}
        ]}),
        &mut html,
        "",
        &mut HashSet::new(),
        false,
    );
    assert_eq!(
        html,
        r#"<div class="sense-tags"><span class="grammar-label topic-label">biology · botany</span></div>"#
    );
}

#[test]
fn wiktionary_example_translation_follows_the_sentence() {
    use serde_json::json;
    let source = json!({"tag":"div","data":{"content":"example-sentence-a"},"content":["Ему́ ",{"tag":"span","content":"не"}," сде́лать."]});
    let translation =
        json!({"tag":"div","data":{"content":"example-sentence-b"},"content":"He won't <do> it."});
    let credit = json!({"tag":"div","data":{"content":"example-sentence-c"},"content":"Book"});
    let render = |children: Value| {
        let mut html = String::new();
        content(
            &json!({"tag":"div","data":{"content":"example-sentence"},"content":children}),
            &mut html,
            "",
            &mut HashSet::new(),
            false,
        );
        html
    };
    assert_eq!(
        render(json!([source, translation, credit])),
        r#"<div class="example-pair"><div class="example-original" style="font-style:italic">Ему́ <span>не</span> сде́лать.</div><div class="example-translation">He won't &lt;do&gt; it.</div><div class="example-credit">Book</div></div>"#
    );
    assert_eq!(
        render(json!([source, credit])),
        r#"<div class="example-pair"><div class="example-original" style="font-style:italic">Ему́ <span>не</span> сде́лать.</div><div class="example-credit">Book</div></div>"#
    );
}

#[test]
fn stressed_reading_and_related_words() {
    use serde_json::json;
    assert_eq!(
        display_heading("ru", "результат", "результа́т"),
        ("результа́т", "")
    );
    assert_eq!(
        display_heading("ru", "замок", "другой"),
        ("замок", "другой")
    );
    let nodes = json!([
        {"tag":"span","data":{"content":"tag","category":"animacy"},"content":"inanimate"},
        {"tag":"span","data":{"content":"tag","category":"gender-masculine"},"content":"masculine"},
        {"tag":"div","data":{"content":"synonyms"},"content":"ито́г"}
    ]);
    let mut html = String::new();
    content(&nodes, &mut html, "", &mut HashSet::new(), false);
    assert!(html.contains("[inanimate · masculine]"));
    assert!(html.contains("Synonyms</small></p>ито́г"));
}

#[test]
fn unmatched_passage_keeps_selectable_source_and_suggestions() {
    let result = SearchResult {
        text: "Dudakları uzatıp soluğu kuvvetle çekerek emmek\n<test>".into(),
        source: "tr".into(),
        target: "en".into(),
        entries: vec![],
        kanji: vec![],
        suggestions: vec!["emmek".into()],
        suggestion_previews: vec![],
        message: "No entry found.".into(),
        matched_length: 0,
        analyses: vec![],
    };
    let (html, _) = render(&result, &mut HashSet::new(), false);
    assert!(html.contains("Dudakları uzatıp soluğu kuvvetle çekerek emmek\n&lt;test&gt;"));
    assert!(!html.contains("No entry found."));
    assert!(html.contains("suggest:0"));
}

#[test]
fn structured_examples_allow_only_bounded_styles() {
    let mut html = String::new();
    content(
        &serde_json::json!({"tag":"div","data":{"content":"example-translation"},
        "content":"One", "style":{"fontSize":"0.92em","paddingTop":"0.3em",
        "paddingLeft":"100em","marginTop":"0;display:none","borderColor":"#429e93",
        "backgroundImage":"url(https://example.org)"}}),
        &mut html,
        "",
        &mut HashSet::new(),
        false,
    );
    assert_eq!(
        html,
        r#"<div class="example-translation" style="font-size:0.92em;padding-top:0.3em;border-color:#429e93;">One</div>"#
    );
}

#[test]
fn bilingual_gloss_keeps_dictionary_weight() {
    let source = serde_json::json!({"tag":"div","data":{"content":"sense"},"content":[
        {"tag":"span","data":{"content":"gloss"},"content":"to go","style":{"fontWeight":"bold"}},
        {"tag":"div","data":{"content":"explanation"},"content":"Bir yere doğru yönelmek"}
    ]});
    let mut html = String::new();
    content(&source, &mut html, "", &mut HashSet::new(), false);
    assert_eq!(
        html,
        r#"<div class="sense"><span class="gloss" style="font-weight:bold">to go</span><div class="explanation">Bir yere doğru yönelmek</div></div>"#
    );
}

#[test]
fn structured_references_preserve_only_dictionary_lookup_targets() {
    let source = serde_json::json!([
        "► ",
        {"tag":"a","href":"?query=g%C3%B6z+%C3%B6n%C3%BCnde&mode=exact","content":"göz önünde"},
        {"tag":"a","href":"https://example.org/","content":"external"}
    ]);
    let mut html = String::new();
    content(&source, &mut html, "", &mut HashSet::new(), false);
    assert_eq!(
        html,
        r#"► <a href="?query=g%C3%B6z+%C3%B6n%C3%BCnde&amp;mode=exact">göz önünde</a>external"#
    );
}

#[test]
fn inline_dictionary_labels_stay_in_source_order() {
    let source = serde_json::json!({"tag":"div","data":{"content":"sense","number":"7"},"content":[
        {"tag":"div","lang":"tr","content":[
            {"tag":"span","content":"","data":{"posLabel":"(n.)"}},
            {"tag":"span","content":"","data":{"senseLabel":"grammar"}},
            "cümle"
        ]}
    ]});
    let mut html = String::new();
    content(&source, &mut html, "", &mut HashSet::new(), false);
    assert!(html.contains(r#"<span class="sense-number">7.</span>"#));
    assert!(html.contains(r#"<div lang="tr"><span class="part-of-speech inline-pos">(n.)</span> <span class="usage">grammar</span> cümle</div>"#));
}

#[test]
fn turkish_wiktionary_renders_each_compact_tag() {
    let source = serde_json::json!([
        {"tag":"span","content":"biol","title":"biology","data":{"content":"tag","category":"topic"}},
        {"tag":"span","content":"🌿","title":"botany","data":{"content":"tag","category":"topic"}},
        "leaf"
    ]);
    let mut html = String::new();
    content(&source, &mut html, "", &mut HashSet::new(), true);
    assert_eq!(
        html,
        r#"<span class="usage" title="biology">biol</span> <span class="usage" title="botany">🌿</span> leaf"#
    );
}

#[test]
fn separate_records_and_preserve_structured_numbering() {
    use serde_json::json;
    let group = json!({"type":"structured-content","content":{"tag":"ol","content":[{"tag":"li","content":"one"}]}});
    let mut images = HashSet::new();
    let mut html = String::new();
    definition_section(&[("", &group), ("", &group)], None, &mut html, &mut images);
    assert_eq!(html.matches("<ol").count(), 2);
    assert!(!html.contains("class=\"definitions\""));
    definition_section(
        &[("", &json!("two")), ("", &json!("three"))],
        None,
        &mut html,
        &mut images,
    );
    assert_eq!(html.matches("entry-senses").count(), 2);
    assert_eq!(html.matches("<ol").count(), 3);
}
