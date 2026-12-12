use crate::{
    forms::words,
    lookup::{folded, key},
    Result,
};
use indexmap::IndexSet;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::HashMap;

pub type Tags = HashMap<String, (String, String)>;

fn plain(node: &Value) -> String {
    match node {
        Value::String(s) => s.clone(),
        Value::Array(children) => children.iter().map(plain).collect(),
        Value::Object(_) => {
            let inner = &node["content"];
            match node["tag"].as_str() {
                Some("rt") => String::new(),
                Some("ruby") => plain(
                    inner
                        .as_array()
                        .and_then(|a| a.iter().find(|c| c.is_object() && c["tag"] != "rt"))
                        .unwrap_or(inner),
                ),
                Some("div" | "li" | "tr" | "br") => plain(inner) + " ",
                _ => plain(inner),
            }
        }
        _ => String::new(),
    }
}

pub(crate) fn gloss(node: &Value) -> String {
    if let Some(text) = node.as_str() {
        return text.trim().into();
    }
    match node["type"].as_str() {
        Some("text") => node["text"].as_str().unwrap_or("").trim().into(),
        Some("structured-content") => words(&plain(&node["content"]))
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

fn tagged(defs: &mut [Value], raw: &str, tags: &Tags) {
    if raw.trim().is_empty() {
        return;
    }
    let mut supplied = IndexSet::new();
    if defs[0]["type"] == "structured-content" {
        let content = &defs[0]["content"];
        for child in content
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(std::slice::from_ref(content))
        {
            if child.as_str().is_some_and(|s| s.trim().is_empty()) {
                continue;
            }
            let data = &child["data"];
            if data["content"] == "forms-label"
                || !(data["class"] == "tag"
                    || matches!(
                        data["content"].as_str(),
                        Some("tag" | "part-of-speech-info")
                    ))
            {
                break;
            }
            supplied.insert(plain(&child["content"]).trim().to_lowercase());
        }
    }
    let mut nodes = vec![];
    for tag in words(raw).collect::<IndexSet<_>>() {
        let (desc, category) = tags
            .get(tag)
            .map(|(d, c)| (d.as_str(), c.as_str()))
            .unwrap_or((tag, ""));
        if supplied.contains(&desc.trim().to_lowercase()) {
            continue;
        }
        let mut data = json!({"content":"tag"});
        if !category.is_empty() {
            data["category"] = category.into()
        }
        nodes.push(json!({"tag":"span","data":data,"content":desc}));
    }
    if nodes.is_empty() {
        return;
    }
    nodes.push(json!(" "));
    for d in defs {
        let value = if d.is_string() {
            d.take()
        } else {
            match d["type"].as_str() {
                Some("text") => d["text"].take(),
                Some("structured-content") => d["content"].take(),
                _ => continue,
            }
        };
        if let Value::Array(children) = value {
            nodes.extend(children)
        } else {
            nodes.push(value)
        }
        *d = json!({"type":"structured-content","content":nodes});
        break;
    }
}

pub fn insert(db: &Connection, row: &[Value], lang: &str, tags: &Tags) -> Result<()> {
    let [Value::String(term), Value::String(reading), labels, rules, score, Value::Array(defs), ..] =
        row
    else {
        return Err("Invalid dictionary entry".into());
    };
    let canonical = key(term, lang);
    if canonical.is_empty() {
        return Ok(());
    }
    let fold = folded(term);
    let reading_key = key(reading, lang);
    let rules = rules.as_str().unwrap_or("");
    let mut regular = vec![];
    for d in defs {
        if let Some(redirect) = d.as_array() {
            if let Some(base) = redirect.first().and_then(Value::as_str) {
                let labels = redirect
                    .get(1)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>();
                db.prepare_cached("INSERT INTO forms VALUES(?,?,?,?,?,?)")?
                    .execute(params![
                        canonical,
                        fold,
                        key(base, lang),
                        serde_json::to_string(&labels)?,
                        reading_key,
                        rules
                    ])?;
            }
        } else {
            regular.push(d.clone())
        }
    }
    if regular.is_empty() {
        return Ok(());
    }
    let glosses = regular
        .iter()
        .map(gloss)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    tagged(&mut regular, labels.as_str().unwrap_or(""), tags);
    let score = match score {
        Value::Null => 0.,
        Value::String(s) if s.is_empty() => 0.,
        Value::String(s) => s.parse()?,
        _ => score.as_f64().ok_or("Invalid term score")?,
    };
    db.prepare_cached("INSERT INTO terms VALUES(NULL,?,?,?,?,?,?,?,?)")?
        .execute(params![
            term,
            reading,
            canonical,
            reading_key,
            fold,
            score,
            rules,
            serde_json::to_string(&regular)?
        ])?;
    db.prepare_cached("INSERT INTO gloss_search(rowid,gloss) VALUES(?,?)")?
        .execute(params![db.last_insert_rowid(), glosses])?;
    Ok(())
}
