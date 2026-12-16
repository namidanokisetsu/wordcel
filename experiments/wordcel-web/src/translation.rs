pub mod managed;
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
        return Err(
            "The local model reached its output limit. Translate a shorter passage.".into(),
        );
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

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub provider: String,
    pub profile: String,
    pub backend: String,
    pub keep_warm: bool,
    pub auto_sentences: bool,
    pub auto_miss: bool,
    pub auto_start: bool,
    #[serde(skip)]
    pub authorization: Option<String>,
    pub endpoint: String,
    pub model: String,
    pub stream: bool,
    pub chunk_size: usize,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "custom".into(),
            profile: "compact".into(),
            backend: "automatic".into(),
            keep_warm: false,
            auto_sentences: false,
            auto_miss: false,
            auto_start: true,
            authorization: None,
            endpoint: "http://127.0.0.1:8766/v1".into(),
            model: "hy-mt3".into(),
            stream: true,
            chunk_size: 2000,
        }
    }
}
pub fn local_endpoint(s: &str) -> Option<String> {
    let (socket, uri) = crate::loopback::address(s, 80)?;
    Some(format!(
        "http://{socket}{}",
        uri.path().trim_end_matches('/')
    ))
}
impl Settings {
    pub fn validate(&mut self) -> Result<()> {
        if !matches!(self.provider.as_str(), "server" | "custom")
            || !matches!(
                self.backend.as_str(),
                "automatic" | "cpu" | "vulkan" | "cuda"
            )
        {
            return Err("Choose a local translation provider and backend.".into());
        }
        if self.provider == "server" && self.authorization.is_none() {
            self.endpoint = Self::default().endpoint;
            self.model = "hy-mt3".into();
        }
        self.endpoint = local_endpoint(&self.endpoint).ok_or("Use a local HTTP endpoint.")?;
        if self.model.trim().is_empty()
            || self.model.chars().count() > 200
            || self.model.chars().any(|c| c < ' ')
        {
            return Err("Enter a local model name.".into());
        }
        self.model = self.model.trim().into();
        if !(256..=2000).contains(&self.chunk_size) {
            return Err("Choose a passage size from 256 to 2,000.".into());
        }
        Ok(())
    }
}
fn language(code: &str) -> Option<&'static str> {
    Some(match code {
        "en" => "English",
        "ja" => "Japanese",
        "tr" => "Turkish",
        "zh" => "Chinese",
        "cmn" => "Chinese",
        "zh-hant" => "Traditional Chinese",
        "zh-tw" => "Traditional Chinese",
        "zh-hk" => "Traditional Chinese",
        "fr" => "French",
        "pt" => "Portuguese",
        "es" => "Spanish",
        "ru" => "Russian",
        "ar" => "Arabic",
        "ko" => "Korean",
        "th" => "Thai",
        "it" => "Italian",
        "de" => "German",
        "vi" => "Vietnamese",
        "ms" => "Malay",
        "id" => "Indonesian",
        "tl" => "Filipino",
        "fil" => "Filipino",
        "hi" => "Hindi",
        "pl" => "Polish",
        "cs" => "Czech",
        "nl" => "Dutch",
        "km" => "Khmer",
        "my" => "Burmese",
        "fa" => "Persian",
        "gu" => "Gujarati",
        "ur" => "Urdu",
        "te" => "Telugu",
        "mr" => "Marathi",
        "he" => "Hebrew",
        "bn" => "Bengali",
        "ta" => "Tamil",
        "uk" => "Ukrainian",
        "bo" => "Tibetan",
        "kk" => "Kazakh",
        "mn" => "Mongolian",
        "ug" => "Uyghur",
        "yue" => "Cantonese",
        "el" => "Greek",
        "sv" => "Swedish",
        "fi" => "Finnish",
        "da" => "Danish",
        "no" => "Norwegian",
        "hu" => "Hungarian",
        "ro" => "Romanian",
        "bg" => "Bulgarian",
        _ => return code.split_once('-').and_then(|(base, _)| language(base)),
    })
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into()
}
pub fn translate(
    agent: &ureq::Agent,
    mut settings: Settings,
    text: &str,
    source: &str,
    target: &str,
    mut progress: impl FnMut(&str),
) -> Result<String> {
    if !settings.enabled {
        return Err("Translation is disabled.".into());
    }
    if text.trim().is_empty() || source == target {
        return Ok(text.into());
    }
    settings.validate()?;
    let target = language(target).ok_or("Unknown translation language.")?;
    let mut result = String::new();
    for (part, separator) in passages(text, settings.chunk_size) {
        let prompt=format!("Translate the following text into {target}. Note that you should only output the translated result without any additional explanation:\n{part}");
        let request = json!({"model":settings.model,"messages":[{"role":"user","content":prompt}],
 "temperature":0.7,"top_p":0.6,"top_k":20,"repeat_penalty":1.05,"min_p":0.0,"max_tokens":4096,"stream":settings.stream});
        let mut post = agent.post(format!("{}/chat/completions", settings.endpoint));
        if let Some(auth) = &settings.authorization {
            post = post.header("Authorization", auth);
        }
        let mut response = post
            .header(
                "Accept",
                if settings.stream {
                    "text/event-stream"
                } else {
                    "application/json"
                },
            )
            .send_json(request)
            .map_err(|e| match e {
                ureq::Error::StatusCode(400 | 422 | 501) if settings.stream => {
                    "Turn off streaming for this server.".to_string()
                }
                ureq::Error::StatusCode(code) => format!("Local translation failed (HTTP {code})."),
                _ => "Cannot reach the local translation server.".to_string(),
            })?;
        if response.status() != 200 {
            return Err("Unexpected translation response.".into());
        }
        let stream = settings.stream
            && response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|s| s.starts_with("text/event-stream"));
        let mut last: Option<Instant> = None;
        let value = decode(response.body_mut().as_reader(), stream, |s| {
            if !s.is_empty() && last.is_none_or(|t| t.elapsed() >= Duration::from_millis(40)) {
                last = Some(Instant::now());
                progress(&format!("{result}{s}"));
            }
        })?;
        result.push_str(&value);
        result.push_str(separator);
        if settings.stream {
            progress(&result);
        }
    }
    Ok(result.trim_end().to_owned())
}

#[test]
fn cancel_during_response_headers() {
    use std::{io::Read, net::TcpListener, sync::mpsc, thread};
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let settings = Settings {
        enabled: true,
        endpoint: format!("http://{}/v1", server.local_addr().unwrap()),
        ..Default::default()
    };
    let agent = agent();
    let request = agent.clone();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(translate(&request, settings, "猫", "ja", "en", |_| {}).is_err());
    });
    let (mut client, _) = server.accept().unwrap();
    let mut buffer = [0; 512];
    assert!(client.read(&mut buffer).unwrap() > 0);
    agent.shutdown();
    assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
}
