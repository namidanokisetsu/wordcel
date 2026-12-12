// Yomitan pitch notation, as adapted by Wordcel's GPL-3.0 dictionary/pitch.py.
use super::escape;
use serde_json::Value;
use std::fmt::Write;
use unicode_normalization::UnicodeNormalization;

pub(super) fn morae(reading: &str) -> Vec<String> {
    let mut parts: Vec<String> = vec![];
    for c in reading.nfc() {
        if let Some(last) = parts
            .last_mut()
            .filter(|_| "ぁぃぅぇぉゃゅょゎァィゥェォャュョヮ".contains(c))
        {
            last.push(c)
        } else {
            parts.push(c.to_string())
        }
    }
    parts
}

pub(super) fn notation(pitch: &Value) -> Option<String> {
    render(pitch, false)
}

pub(super) fn card(pitch: &Value) -> Option<String> {
    render(pitch, true)
}

fn render(pitch: &Value, card: bool) -> Option<String> {
    let reading = pitch["reading"].as_str()?;
    if !(1..=256).contains(&reading.chars().count()) {
        return None;
    }
    let parts = morae(reading);
    let levels: Vec<bool>;
    let position: String;
    if let Some(n) = pitch["position"].as_u64() {
        position = n.to_string();
        levels = (0..=parts.len() as u64)
            .map(|i| {
                if n == 1 {
                    i == 0
                } else {
                    i > 0 && (n == 0 || i < n)
                }
            })
            .collect();
    } else {
        let pattern = pitch["position"].as_str()?;
        if !(1..=257).contains(&pattern.len()) || !pattern.bytes().all(|c| matches!(c, b'H' | b'L'))
        {
            return None;
        }
        position = pattern.into();
        levels = pattern.bytes().map(|c| c == b'H').collect();
    }
    let mut out = if card {
        String::new()
    } else {
        String::from("<span class=\"pitch\">")
    };
    for (i, mora) in parts.iter().enumerate() {
        let marked = |key: &str| {
            pitch[key]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v.as_u64() == Some(i as u64 + 1)))
        };
        let high = levels.get(i) == Some(&true);
        let drop = high && levels.get(i + 1) == Some(&false);
        let nasal = marked("nasal");
        let devoice = marked("devoice");
        let mut text = mora.clone();
        if nasal {
            let mut chars = mora.chars();
            text = chars
                .next()?
                .to_string()
                .nfd()
                .filter(|c| !matches!(c, '\u{3099}' | '\u{309a}'))
                .chain(chars)
                .collect();
        }
        if card {
            let mut html = super::anki::field(&text);
            if nasal {
                html.push_str(r##"<sup style="color:#c83c28">○</sup>"##);
            }
            if devoice {
                html = format!(
                    r#"<span style="border:1px dotted #c83c28;border-radius:50%">{html}</span>"#
                );
            }
            if high {
                html = format!(r#"<span style="text-decoration:overline">{html}</span>"#);
            }
            out.push_str(&html);
            if drop {
                out.push('ꜜ');
            }
        } else {
            let mut class = "mora".to_owned();
            for (enabled, name) in [
                (high, " high"),
                (drop, " drop"),
                (nasal, " nasal"),
                (devoice, " devoiced"),
            ] {
                if enabled {
                    class.push_str(name);
                }
            }
            write!(out, r#"<span class="{class}">{}</span>"#, escape(&text)).unwrap();
        }
    }
    write!(out, " [{position}]").unwrap();
    for tag in pitch["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if card {
            write!(out, " · {}", super::anki::field(tag)).unwrap();
        } else {
            write!(out, " {}", escape(tag)).unwrap();
        }
    }
    if !card {
        out.push_str("</span>");
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn pitch_marks_and_unknown_suffix() {
        assert_eq!(
            morae("きょうアームいっぽん"),
            ["きょ", "う", "ア", "ー", "ム", "い", "っ", "ぽ", "ん"]
        );
        for (position, high, drop) in [
            (json!(0), 2, 0),
            (json!(1), 1, 1),
            (json!(2), 1, 1),
            (json!(3), 2, 1),
            (json!("LHH"), 2, 0),
        ] {
            let html = notation(&json!({"reading":"おとこ","position":position})).unwrap();
            assert_eq!(html.matches(" high").count(), high);
            assert_eq!(html.matches(" drop").count(), drop);
        }
        let html=notation(&json!({"reading":"ぎゃく","position":"HL","nasal":[1],"devoice":[2],"tags":["<rare>"]})).unwrap();
        assert!(
            html.contains("nasal\">きゃ")
                && html.contains("devoiced\">く")
                && html.ends_with("&lt;rare&gt;</span>")
        );
    }
}
