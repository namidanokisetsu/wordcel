use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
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
        let settings = self.audio(profile);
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
            settings.path = path;
            settings.names = names;
        } else if let Some(enabled) = enabled {
            if enabled.iter().any(|name| !settings.names.contains(name))
                || enabled.iter().collect::<IndexSet<_>>().len() != enabled.len()
            {
                return Err("Invalid recording sources.".into());
            }
            settings.enabled = enabled;
        } else {
            settings = Settings {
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
        let tx = worker.tx.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel::<Request>();
            let proxy = proxy.clone();
            let current = worker.current.clone();
            std::thread::spawn(move || {
                let mut db = None;
                while let Ok(mut job) = rx.recv() {
                    for next in rx.try_iter() {
                        job = next;
                    }
                    let data = match job.load(&mut db) {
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
            request,
            settings,
            term,
            reading,
        });
    }
}
#[derive(Default)]
pub(super) struct Worker {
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
    request: u64,
    settings: Settings,
    term: String,
    reading: String,
}
impl Request {
    fn load(
        &self,
        db: &mut Option<(PathBuf, Repository)>,
    ) -> Result<(wordcel_web::audio::Clip, String)> {
        let settings = &self.settings;
        if settings.enabled.is_empty() {
            return Err("No recording source enabled.".into());
        }
        if db.as_ref().is_none_or(|(path, _)| *path != settings.path) {
            *db = Some((
                settings.path.clone(),
                Repository::open(&settings.path).map_err(|_| "Cannot open audio database.")?,
            ));
        }
        let clip = db
            .as_ref()
            .unwrap()
            .1
            .load(&self.term, &self.reading, &settings.enabled, true)?
            .ok_or("No recording found.")?;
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
