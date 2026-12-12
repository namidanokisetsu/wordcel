use crate::Result;
use regex::Regex;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use std::sync::LazyLock;

const LIMIT: u64 = 1024 * 1024;
const INVALID: &str = "The local server returned an invalid translation stream.";
const LARGE: &str = "The local translation response was too large.";

pub fn passages(mut text: &str, limit: usize) -> Vec<(&str, &str)> {
    static BREAKS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        [r"\n\s*\n", r"[。！？]|[.!?](?:\s+|$)", r"\s+"]
            .map(|s| Regex::new(s).unwrap())
            .into()
    });
    let mut parts = Vec::new();
    while let Some((end, _)) = text.char_indices().nth(limit.max(1)) {
        let window = &text[..end];
        let n = BREAKS
            .iter()
            .find_map(|r| r.find_iter(window).last().map(|m| m.end()))
            .unwrap_or(end);
        let raw = &text[..n];
        text = &text[n..];
        let content = raw.trim_end();
        if !content.is_empty() {
            parts.push((
                content,
                if raw == content {
                    "\n"
                } else {
                    &raw[content.len()..]
                },
            ));
        }
    }
    if !text.trim().is_empty() {
        parts.push((text, ""));
    }
    parts
}

fn visible(mut text: &str, complete: bool) -> Result<&str> {
    text = text.trim_start();
    while text.starts_with("<think>") {
        if let Some((_, tail)) = text.split_once("</think>") {
            text = tail.trim_start();
        } else if complete {
            return Err(
                "The local model returned incomplete reasoning. Try a shorter passage.".into(),
            );
        } else {
            return Ok("");
        }
    }
    if !complete && "<think>".starts_with(text) {
        return Ok("");
    }
    Ok(text)
}

fn finish(text: &str, reason: &Value) -> Result<String> {
    if reason == "length" {
        return Err("The local model reached its output limit. Translate a shorter passage.".into());
    }
    let result = visible(text.trim(), true)?;
    if result.is_empty() {
        return Err("The local server returned no translated text.".into());
    }
    Ok(result.into())
}

pub fn decode(input: impl Read, stream: bool, mut progress: impl FnMut(&str)) -> Result<String> {
    let mut source = BufReader::new(input.take(LIMIT + 1));
    if !stream {
        let mut body = Vec::new();
        source.read_to_end(&mut body)?;
        if body.len() as u64 > LIMIT {
            return Err(LARGE.into());
        }
        let data: Value = serde_json::from_slice(&body)?;
        let choice = &data["choices"][0];
        return finish(
            choice["message"]["content"]
                .as_str()
                .ok_or("Invalid translation response.")?,
            &choice["finish_reason"],
        );
    }
    let mut payload = Vec::new();
    let mut text = String::new();
    let mut reason = Value::Null;
    let mut total = 0;
    let mut line = String::new();
    loop {
        line.clear();
        let count = source.read_line(&mut line).map_err(|_| INVALID)?;
        total += count as u64;
        if total > LIMIT {
            return Err(LARGE.into());
        }
        if count == 0 || !line.ends_with('\n') {
            return Err("The local translation stream ended early.".into());
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if let Some(data) = line.strip_prefix("data:") {
            payload.push(data.trim_start_matches(' ').to_owned());
            continue;
        }
        if !line.is_empty() || payload.is_empty() {
            continue;
        }
        let data = payload.join("\n");
        payload.clear();
        if data == "[DONE]" {
            return finish(&text, &reason);
        }
        let event: Value = serde_json::from_str(&data).map_err(|_| INVALID)?;
        if event.get("error").is_some() {
            return Err(INVALID.into());
        }
        let choices = event["choices"].as_array().ok_or(INVALID)?;
        if choices.is_empty() && event["usage"].is_object() {
            continue;
        }
        let choice = choices.first().ok_or(INVALID)?;
        let delta = choice["delta"].as_object().ok_or(INVALID)?;
        if let Some(v) = choice["finish_reason"].as_str().filter(|v| !v.is_empty()) {
            reason = v.into();
        }
        if let Some(v) = delta.get("content").filter(|v| !v.is_null()) {
            let s = v.as_str().ok_or(INVALID)?;
            if !s.is_empty() {
                text.push_str(s);
                progress(visible(&text, false)?);
            }
        }
    }
}
