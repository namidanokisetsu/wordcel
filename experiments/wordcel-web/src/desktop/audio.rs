mod ema;

use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicU64;
use wordcel_web::audio::{Clip, Repository};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    playback: Playback,
    path: PathBuf,
    names: Vec<String>,
    preferred: String,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    volume: u8,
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

impl Desktop {
    fn audio(&self, profile: &str) -> Settings {
        serde_json::from_value(self.settings["audio"][profile].clone()).unwrap_or_default()
    }

    pub(super) fn recordings(&self) -> Value {
        self.recordings_for(&self.active)
    }

    pub(super) fn recordings_for(&self, profile: &str) -> Value {
        let mut settings = self.audio(profile);
        let ema = ema::available();
        settings.playback.resolve_voice(self.language(profile), ema);
        json!({"playback":settings.playback,"file":settings.path.file_name().and_then(|name| name.to_str()),
            "names":settings.names,"preferred":settings.preferred,"ema":ema})
    }

    pub(super) fn save_recordings(
        &mut self,
        new: Option<(PathBuf, Vec<String>)>,
        playback: Option<Playback>,
        preferred: Option<String>,
        remove: bool,
    ) -> Result<()> {
        let mut settings = self.audio(&self.active);
        if let Some((path, names)) = new {
            if names.is_empty() {
                return Err("No recordings found.".into());
            }
            if path != settings.path || !names.contains(&settings.preferred) {
                settings.preferred.clear();
            }
            settings.path = path;
            settings.names = names;
        }
        if remove {
            settings.path.clear();
            settings.names.clear();
            settings.preferred.clear();
        }
        if let Some(source) = preferred {
            if !source.is_empty() && !settings.names.contains(&source) {
                return Err("Choose a recording source.".into());
            }
            settings.preferred = source;
        }
        if let Some(value) = playback {
            if value.volume > 100 {
                return Err("Invalid volume.".into());
            }
            settings.playback = value;
        }
        let mut next = self.settings.clone();
        next["audio"][&self.active] = json!(settings);
        save(&self.settings_path, &next)?;
        self.settings = next;
        Ok(())
    }

    pub(super) fn prepare_recordings(&self, path: PathBuf, commands: Sender<Action>) {
        let profile = self.active.clone();
        std::thread::spawn(move || {
            let result = Repository::open(&path)
                .and_then(|db| db.sources())
                .map(|names| (path, names))
                .map_err(|_| "Cannot read audio database.".to_string());
            let _ = commands.send(Action::AudioReady { profile, result });
        });
    }

    pub(super) fn play(
        &self,
        profile: &str,
        worker: &mut Worker,
        proxy: &EventLoopProxy<Message>,
        request: u64,
        action: AudioRequest,
    ) {
        if !matches!(action, AudioRequest::Sources { .. }) {
            worker.latest.store(request, Ordering::Release);
        }
        let latest = worker.latest.clone();
        let send = worker.tx.get_or_insert_with(|| {
            let (send, receive) = std::sync::mpsc::channel::<(u64, Settings, AudioRequest)>();
            let proxy = proxy.clone();
            std::thread::spawn(move || {
                let mut db = None;
                let mut ema = None;
                while let Ok((request, settings, action)) = receive.recv() {
                    let is_menu = matches!(action, AudioRequest::Sources { .. });
                    let cancelled = || !is_menu && latest.load(Ordering::Acquire) != request;
                    if cancelled() {
                        continue;
                    }
                    let kind = if is_menu { "audioChoices" } else { "clip" };
                    let result = perform(action, &settings, &mut db, &mut ema, cancelled);
                    if !cancelled() {
                        let data =
                            result.unwrap_or_else(|error| json!({"error":error.to_string()}));
                        let _ = proxy.send_event(Message::Result(
                            json!({"version":1,"type":kind,"request":request,"data":data}),
                        ));
                    }
                }
            });
            send
        });
        let _ = send.send((request, self.audio(profile), action));
    }
}

#[derive(Default)]
pub(super) struct Worker {
    latest: Arc<AtomicU64>,
    tx: Option<Sender<(u64, Settings, AudioRequest)>>,
}

impl Worker {
    pub(super) fn stop(&self) {
        self.latest.store(0, Ordering::Release);
    }
}

fn perform(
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
            *ema = Some(ema::Voice::open()?);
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
