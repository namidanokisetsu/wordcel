use crate::{lookup::Entry, search::SearchResult};
use indexmap::IndexMap;
use serde_json::Value;
use std::fmt::Write;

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

fn content(node: &Value, preview: bool, out: &mut String) {
    match node {
        Value::String(s) => out.push_str(&escape(s)),
        Value::Array(children) => {
            for child in children {
                content(child, preview, out);
            }
        }
        Value::Object(_) => {
            if node["type"] == "text" {
                content(&node["text"], preview, out);
                return;
            }
            let kind = node["data"]["content"].as_str().unwrap_or("");
            let class = match kind {
                "examples" | "example" => "example",
                "part-of-speech-info" => "part-of-speech",
                "tag" => "grammar-label",
                _ => "",
            };
            if preview && matches!(class, "example" | "grammar-label") {
                return;
            }
            let tag = match node["tag"].as_str() {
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
                if !class.is_empty() {
                    write!(out, " class=\"{class}\"").unwrap();
                }
                if let Some(dir @ ("rtl" | "ltr")) = node["dir"].as_str() {
                    write!(out, " dir=\"{dir}\"").unwrap();
                }
                out.push('>');
            }
            content(&node["content"], preview, out);
            if let Some(t) = tag {
                write!(out, "</{t}>").unwrap();
            }
        }
        _ => {}
    }
}

pub fn render(result: &SearchResult, preview: bool) -> String {
    let mut html = String::new();
    let mut groups = IndexMap::<_, IndexMap<_, Vec<&Entry>>>::new();
    for e in &result.entries {
        groups
            .entry((&e.term, &e.reading))
            .or_default()
            .entry(&e.source)
            .or_default()
            .push(e);
    }
    for ((word, reading), sources) in groups {
        write!(html, "<section class=\"word-group\" data-group><header class=\"headword\" data-slot=\"headword\"><h2 dir=\"{}\">", direction(word)).unwrap();
        if !reading.is_empty() && reading != word {
            write!(
                html,
                "<ruby>{}<rt>{}</rt></ruby>",
                escape(word),
                escape(reading)
            )
            .unwrap();
        } else {
            html.push_str(&escape(word));
        }
        html.push_str("</h2></header><div class=\"dictionaries\" data-slot=\"dictionaries\">");
        for (source, entries) in sources {
            let name = escape(source);
            write!(html,"<section class=\"dictionary\" data-dictionary=\"{name}\"><details open><summary class=\"source\"><small>{name}</small></summary>").unwrap();
            let definitions: Vec<_> = entries.iter().flat_map(|e| &e.definitions).collect();
            let list = definitions.len() > 1;
            if list {
                html.push_str("<ol>")
            }
            for definition in definitions {
                let tag = if list { "li" } else { "div" };
                write!(
                    html,
                    "<{tag} dir=\"{}\">",
                    direction(definition.as_str().unwrap_or(""))
                )
                .unwrap();
                content(definition, preview, &mut html);
                write!(html, "</{tag}>").unwrap();
            }
            if list {
                html.push_str("</ol>")
            }
            html.push_str("</details></section>");
        }
        html.push_str("</div></section>");
    }
    if result.entries.is_empty() {
        write!(html, "<p>{}</p>", escape(&result.message)).unwrap();
        for (i, s) in result.suggestions.iter().enumerate() {
            write!(html, "<a href=\"suggest:{i}\">{}</a> ", escape(s)).unwrap();
        }
    }
    html
}
