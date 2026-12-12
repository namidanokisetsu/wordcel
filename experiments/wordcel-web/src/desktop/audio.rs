mod online;
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use online::SOURCES;
use serde::{Deserialize, Serialize};
use wordcel_web::audio::Repository;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    playback: Playback,
    path: PathBuf,
    names: Vec<String>,
    enabled: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Playback {
    autoplay: String,
    volume: u8,
    speech: String,
    voice: String,
}
impl Default for Playback {
    fn default() -> Self {
        Self {
            autoplay: "pin".into(),
            volume: 80,
            speech: "auto".into(),
            voice: String::new(),
        }
    }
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
        for source in SOURCES {
            if source == online::JPOD
                && self.language(profile) != "ja"
                && self.partner(profile) != "ja"
                && !settings.enabled.iter().any(|name| name == source)
            {
                continue;
            }
            if !settings.names.iter().any(|s| s == source) {
                settings.names.push(source.into())
            }
        }
        json!({"playback":settings.playback,"file":settings.path.file_name().and_then(|v|v.to_str()),"names":settings.names,"enabled":settings.enabled})
    }
    pub(super) fn save_recordings(
        &mut self,
        new: Option<(PathBuf, Vec<String>)>,
        enabled: Option<Vec<String>>,
        playback: Option<Playback>,
    ) -> Result<()> {
        let mut settings = self.audio(&self.active);
        if let Some((path, names)) = new {
            if names.is_empty() {
                return Err("No recordings found.".into());
            }
            let online: Vec<_> = settings
                .enabled
                .iter()
                .filter(|s| SOURCES.contains(&s.as_str()) && !settings.names.contains(s))
                .cloned()
                .collect();
            if names.iter().any(|s| SOURCES.contains(&s.as_str())) {
                return Err("Reserved source name.".into());
            }
            if settings.path == path {
                settings.enabled.retain(|name| names.contains(name));
                for name in &names {
                    if !settings.names.contains(name) {
                        settings.enabled.push(name.clone());
                    }
                }
            } else {
                settings.enabled = names.clone();
            }
            settings.enabled.extend(online);
            settings.path = path;
            settings.names = names;
        } else if let Some(enabled) = enabled {
            if enabled
                .iter()
                .any(|name| !settings.names.contains(name) && !SOURCES.contains(&name.as_str()))
                || enabled.iter().collect::<IndexSet<_>>().len() != enabled.len()
            {
                return Err("Invalid recording sources.".into());
            }
            settings.enabled = enabled;
        } else {
            settings
                .enabled
                .retain(|s| SOURCES.contains(&s.as_str()) && !settings.names.contains(s));
            settings = Settings {
                enabled: settings.enabled,
                playback: settings.playback,
                ..Default::default()
            };
        }
        if let Some(value) = playback {
            if value.volume > 100
                || !matches!(value.autoplay.as_str(), "lookup" | "pin" | "off")
                || !matches!(value.speech.as_str(), "off" | "auto" | "term" | "reading")
            {
                return Err("Invalid playback settings.".into());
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
        language: Option<String>,
        worker: &mut Worker,
        proxy: &EventLoopProxy<Message>,
        request: u64,
        term: String,
        reading: String,
        source: Option<String>,
    ) {
        let mut settings = self.audio(profile);
        if let Some(source) = source {
            settings.enabled.retain(|s| *s == source);
        }
        let language = language
            .as_deref()
            .filter(|s| *s == self.partner(profile))
            .unwrap_or_else(|| self.language(profile))
            .to_string();
        worker.latest.store(request, Ordering::Release);
        let latest = worker.latest.clone();
        let tx = worker.tx.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel::<Request>();
            let proxy = proxy.clone();
            let current = worker.current.clone();
            std::thread::spawn(move || {
                let mut db = None;
                let mut online = online::Online::default();
                while let Ok(mut job) = rx.recv() {
                    for next in rx.try_iter() {
                        job = next;
                    }
                    let data = match job.load(&mut db, &mut online, || {
                        latest.load(Ordering::Acquire) != job.request
                    }) {
                        Ok((clip, uri)) => {
                            let data = json!({"source":clip.source,"uri":uri});
                            *current.lock().unwrap() = Some(Arc::new(Recording {
                                request: job.request,
                                term: job.term,
                                reading: job.reading,
                                clip,
                            }));
                            data
                        }
                        Err(e) => json!({"error":e.to_string()}),
                    };
                    let _ = proxy.send_event(Message::Result(
                        json!({"version":1,"type":"clip","request":job.request,"data":data}),
                    ));
                }
            });
            tx
        });
        let _ = tx.send(Request {
            language,
            request,
            settings,
            term,
            reading,
        });
    }
}
#[derive(Default)]
pub(super) struct Worker {
    latest: Arc<std::sync::atomic::AtomicU64>,
    tx: Option<Sender<Request>>,
    current: Arc<std::sync::Mutex<Option<Arc<Recording>>>>,
}
pub(super) struct Recording {
    request: u64,
    pub term: String,
    pub reading: String,
    pub clip: wordcel_web::audio::Clip,
}
impl Worker {
    pub(super) fn snapshot(&self, request: Option<u64>) -> Option<Arc<Recording>> {
        let id = request?;
        self.current
            .lock()
            .ok()?
            .as_ref()
            .filter(|r| r.request == id)
            .cloned()
    }
}
struct Request {
    language: String,
    request: u64,
    settings: Settings,
    term: String,
    reading: String,
}
impl Request {
    fn load(
        &self,
        db: &mut Option<(PathBuf, Repository)>,
        online: &mut online::Online,
        cancel: impl Fn() -> bool,
    ) -> Result<(wordcel_web::audio::Clip, String)> {
        let settings = &self.settings;
        if settings.enabled.is_empty() {
            return Err("No recording source enabled.".into());
        }
        let mut found = None;
        let mut sources = settings.enabled.as_slice();
        while !sources.is_empty() && found.is_none() && !cancel() {
            let count = sources
                .iter()
                .take_while(|s| !SOURCES.contains(&s.as_str()) || settings.names.contains(s))
                .count();
            if count == 0 {
                found = online.lookup(
                    &self.term,
                    &self.reading,
                    &self.language,
                    &sources[0],
                    &cancel,
                );
                sources = &sources[1..];
                continue;
            }
            if db.as_ref().is_none_or(|(path, _)| *path != settings.path) {
                *db = Repository::open(&settings.path)
                    .ok()
                    .map(|repo| (settings.path.clone(), repo));
            }
            if let Some((_, repo)) = db {
                found = repo.load(&self.term, &self.reading, &sources[..count], true)?;
            }
            sources = &sources[count..];
        }
        let clip = found.ok_or("No recording found.")?;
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
        let uri = format!("data:audio/{mime};base64,{}", STANDARD.encode(&clip.data));
        Ok((clip, uri))
    }
}
