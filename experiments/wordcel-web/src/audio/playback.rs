mod ema;

use super::{Clip, Repository};
use crate::Result;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub playback: Playback,
    pub path: PathBuf,
    pub names: Vec<String>,
    pub preferred: String,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    pub volume: u8,
    voice: Option<String>,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            volume: 80,
            voice: None,
        }
    }
}

impl Playback {
    fn resolve_voice(&mut self, language: &str, ema_available: bool) {
        if self.voice.is_none() && language == "tr" && ema_available {
            self.voice = Some("wordcel:ema".into());
        }
    }
}

#[test]
fn turkish_prefers_ema_until_the_user_picks_a_voice() {
    let mut playback = Playback::default();
    playback.resolve_voice("ja", true);
    playback.resolve_voice("tr", false);
    assert!(playback.voice.is_none());
    playback.resolve_voice("tr", true);
    assert_eq!(playback.voice.as_deref(), Some("wordcel:ema"));
    playback.voice = Some(String::new());
    playback.resolve_voice("tr", true);
    assert_eq!(playback.voice.as_deref(), Some(""));
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AudioRequest {
    Recording {
        term: String,
        reading: String,
        source: Option<String>,
    },
    Sources {
        term: String,
        reading: String,
    },
    Ema {
        text: String,
    },
}

impl Settings {
    pub fn from_profile(settings: &Value, profile: &str) -> Self {
        serde_json::from_value(settings["audio"][profile].clone()).unwrap_or_default()
    }

    pub fn description(mut self, language: &str, resources: &Path) -> Value {
        let ema = ema::available(resources);
        self.playback.resolve_voice(language, ema);
        json!({"playback":self.playback,"file":self.path.file_name().and_then(|name| name.to_str()),
            "names":self.names,"preferred":self.preferred,"ema":ema})
    }
}

#[derive(Default)]
pub struct Player {
    database: Option<(PathBuf, Repository)>,
    ema: Option<ema::Voice>,
}

impl Player {
    pub fn perform(
        &mut self,
        resources: &Path,
        action: AudioRequest,
        settings: &Settings,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value> {
        perform(
            resources,
            action,
            settings,
            &mut self.database,
            &mut self.ema,
            cancelled,
        )
    }
}

fn perform(
    resources: &Path,
    action: AudioRequest,
    settings: &Settings,
    database: &mut Option<(PathBuf, Repository)>,
    ema: &mut Option<ema::Voice>,
    cancelled: impl Fn() -> bool,
) -> Result<Value> {
    if let AudioRequest::Ema { text } = action {
        if text.chars().count() > 2000 {
            return Err("Choose at most 2,000 characters.".into());
        }
        if ema.is_none() {
            *ema = Some(ema::Voice::open(resources)?);
        }
        let data = ema.as_mut().unwrap().speak(&text, cancelled)?;
        return Ok(clip_json(Clip {
            source: "EMA Lightning".into(),
            filename: "speech.wav".into(),
            data,
        }));
    }
    if settings.path.as_os_str().is_empty() {
        return Err("No audio database.".into());
    }
    if database
        .as_ref()
        .is_none_or(|(path, _)| *path != settings.path)
    {
        *database = Some((settings.path.clone(), Repository::open(&settings.path)?));
    }
    let repo = &database.as_ref().unwrap().1;
    match action {
        AudioRequest::Sources { term, reading } => {
            Ok(json!({"sources":repo.matching_sources(&term, &reading)?}))
        }
        AudioRequest::Recording {
            term,
            reading,
            source,
        } => {
            let strict = source.is_some();
            let order: Vec<_> = source
                .into_iter()
                .chain(
                    (!strict && !settings.preferred.is_empty()).then(|| settings.preferred.clone()),
                )
                .collect();
            Ok(clip_json(
                repo.load(&term, &reading, &order, strict)?
                    .ok_or("No recording found.")?,
            ))
        }
        AudioRequest::Ema { .. } => unreachable!(),
    }
}

fn clip_json(clip: Clip) -> Value {
    let mime = match clip
        .filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "wav" => "wav",
        "m4a" | "mp4" => "mp4",
        "ogg" | "opus" => "ogg",
        "flac" => "flac",
        "webm" => "webm",
        _ => "mpeg",
    };
    json!({"source":clip.source,"uri":format!("data:audio/{mime};base64,{}", STANDARD.encode(clip.data))})
}
