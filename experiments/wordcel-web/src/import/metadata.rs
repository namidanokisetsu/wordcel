use crate::{lookup::key, Result};
use indexmap::IndexSet;
use regex::Regex;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::sync::LazyLock;

pub fn frequency(data: &Value) -> Result<(Option<f64>, String)> {
    static RANK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:\d+|\d{1,3}(?:,\d{3})+)(?:\.\d+)?$").unwrap());
    let (value, label) = if data.is_object() {
        if !data["value"].is_number()
            || !(data["displayValue"].is_null() || data["displayValue"].is_string())
        {
            return Err("Invalid frequency object".into());
        }
        (&data["value"], data["displayValue"].as_str())
    } else {
        (data, None)
    };
    let (rank, text) = if let Some(s) = value.as_str() {
        (
            if RANK.is_match(s.trim()) {
                Some(s.trim().replace(',', "").parse::<f64>()?)
            } else {
                None
            },
            s.to_string(),
        )
    } else {
        (
            Some(value.as_f64().ok_or("Expected a frequency value")?),
            value.to_string(),
        )
    };
    if rank.is_some_and(|n| !n.is_finite() || n < 0.) {
        return Err("Invalid frequency rank".into());
    }
    Ok((rank, label.map(str::to_string).unwrap_or(text)))
}

fn markers(data: Option<&Value>) -> Result<Vec<u64>> {
    let Some(value) = data else { return Ok(vec![]) };
    let values = value
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(std::slice::from_ref(value));
    let mut result = IndexSet::new();
    for v in values {
        result.insert(v.as_u64().ok_or("Invalid pronunciation marker")?);
    }
    Ok(result.into_iter().collect())
}

pub fn term_meta(db: &Connection, row: &[Value], lang: &str) -> Result<()> {
    let [Value::String(term), Value::String(mode), data] = row else {
        return Err("Invalid term metadata".into());
    };
    if mode == "freq" && !term.trim().is_empty() {
        let (reading, value) = if let Some(value) = data.get("frequency") {
            (
                data["reading"]
                    .as_str()
                    .ok_or("Missing frequency reading")?,
                value,
            )
        } else {
            ("", data)
        };
        let (rank, label) = frequency(value)?;
        db.prepare_cached("INSERT INTO frequencies VALUES(?,?,?,?)")?
            .execute(params![key(term, lang), key(reading, lang), rank, label])?;
    } else if mode == "pitch" && lang == "ja" {
        let reading = data["reading"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Missing pitch reading")?;
        for accent in data["pitches"].as_array().ok_or("Missing pitch patterns")? {
            let pos = &accent["position"];
            if !pos.is_u64()
                && !pos
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && s.chars().all(|c| matches!(c, 'H' | 'L')))
            {
                return Err("Invalid pitch position".into());
            }
            let tags = accent.get("tags").cloned().unwrap_or_else(|| json!([]));
            if !tags
                .as_array()
                .is_some_and(|a| a.iter().all(Value::is_string))
            {
                return Err("Invalid pitch tags".into());
            }
            let data = json!({"position":pos,"nasal":markers(accent.get("nasal"))?,"devoice":markers(accent.get("devoice"))?,"tags":tags});
            if !term.trim().is_empty() {
                db.prepare_cached("INSERT INTO pitches VALUES(?,?,?,?)")?
                    .execute(params![
                        key(term, lang),
                        key(reading, lang),
                        reading,
                        data.to_string()
                    ])?;
            }
        }
    }
    Ok(())
}

pub fn kanji(db: &Connection, row: &[Value]) -> Result<()> {
    if row.len() < 4 || !row[..4].iter().all(Value::is_string) || row[0] == "" {
        return Err("Invalid kanji row".into());
    }
    let (meanings, stats) = if row.get(4).is_some_and(Value::is_array) {
        if row.len() != 6
            || !row[5]
                .as_object()
                .is_some_and(|m| m.values().all(Value::is_string))
        {
            return Err("Invalid kanji stats".into());
        }
        (row[4].clone(), row[5].clone())
    } else {
        (json!(row[4..]), json!({}))
    };
    if !meanings.as_array().unwrap().iter().all(Value::is_string) {
        return Err("Invalid kanji meanings".into());
    }
    let split = |n: usize| crate::forms::words(row[n].as_str().unwrap()).collect::<Vec<_>>();
    let data = json!({"onyomi":split(1),"kunyomi":split(2),"tags":split(3),"meanings":meanings,"stats":stats});
    db.prepare_cached("INSERT OR REPLACE INTO kanji VALUES(?,?)")?
        .execute(params![row[0].as_str(), data.to_string()])?;
    Ok(())
}
