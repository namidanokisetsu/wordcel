use super::*;
use std::sync::atomic::AtomicU64;
pub use wordcel_web::audio::playback::{AudioRequest, Playback};
use wordcel_web::audio::{
    playback::{Player, Settings},
    Repository,
};

impl Desktop {
    fn audio(&self, profile: &str) -> Settings {
        Settings::from_profile(&self.settings, profile)
    }

    pub(super) fn recordings(&self) -> Value {
        self.recordings_for(&self.active)
    }

    pub(super) fn recordings_for(&self, profile: &str) -> Value {
        self.audio(profile).description(
            self.language(profile),
            &super::setup::resources().unwrap_or_default(),
        )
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
                let resources = super::setup::resources().unwrap_or_default();
                let mut player = Player::default();
                while let Ok((request, settings, action)) = receive.recv() {
                    let is_menu = matches!(action, AudioRequest::Sources { .. });
                    let cancelled = || !is_menu && latest.load(Ordering::Acquire) != request;
                    if cancelled() {
                        continue;
                    }
                    let kind = if is_menu { "audioChoices" } else { "clip" };
                    let result = player.perform(&resources, action, &settings, cancelled);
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
