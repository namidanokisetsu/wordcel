use crate::{Action, Layout, Message};
use directories::ProjectDirs;
use indexmap::IndexSet;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
        Arc,
    },
};
use tao::event_loop::EventLoopProxy;
use wordcel_web::{
    inventory::Library,
    ocr::Hit,
    render,
    search::{sentence, Search},
    Result,
};

pub struct Options {
    #[cfg(any(windows, target_os = "macos"))]
    replay: Option<(PathBuf, [i32; 2])>,
    pub scan: bool,
    pub background: bool,
    pub exit_on_close: bool,
    pub writable: bool,
    archives: Vec<PathBuf>,
    pub root: PathBuf,
    pub library: PathBuf,
    pub profile: Option<String>,
    pub query: String,
    pub report: Option<PathBuf>,
    pub import_settings: Option<PathBuf>,
    pub hover: bool,
    pub offset: usize,
    pub vertical: bool,
}

fn native_tls() -> ureq::tls::TlsConfig {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build()
}

fn model_directory() -> Result<PathBuf> {
    // A supplied dictionary or settings folder must never select an executable.
    Ok(ProjectDirs::from("org", "Wordcel", "Wordcel Rust Dev")
        .ok_or("Missing application data directory")?
        .data_local_dir()
        .join("translation"))
}

impl Options {
    pub fn parse() -> Result<Self> {
        let dirs = ProjectDirs::from("org", "Wordcel", "Wordcel Rust Dev")
            .ok_or("Missing application data directory")?;
        let mut root = dirs.data_local_dir().to_owned();
        let mut library = None;
        #[cfg(any(windows, target_os = "macos"))]
        let mut replay = None;
        let mut archives = vec![];
        let mut profile = None;
        let mut report = None;
        let mut import_settings = None;
        let mut query = String::new();
        let mut hover = false;
        let mut scan = false;
        let mut background = false;
        let mut exit_on_close = false;
        let mut offset = 0;
        let mut vertical = false;
        let mut args = std::env::args_os().skip(1);
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or("Missing option value");
            match flag.to_str() {
                Some("--data-dir") => root = value()?.into(),
                Some("--import-settings") => import_settings = Some(PathBuf::from(value()?)),
                Some("--import") => archives.push(PathBuf::from(value()?)),
                Some("--library") => library = Some(PathBuf::from(value()?)),
                Some("--profile") => {
                    profile = Some(value()?.into_string().map_err(|_| "Invalid profile")?)
                }
                Some("--query") => query = value()?.into_string().map_err(|_| "Invalid query")?,
                Some("--paint-report") => report = Some(PathBuf::from(value()?)),
                #[cfg(any(windows, target_os = "macos"))]
                Some("--ocr-image") => {
                    replay = Some((
                        PathBuf::from(value()?),
                        [
                            value()?.to_string_lossy().parse()?,
                            value()?.to_string_lossy().parse()?,
                        ],
                    ));
                    hover = true;
                }
                #[cfg(any(windows, target_os = "macos"))]
                Some("--scan") => scan = true,
                #[cfg(any(windows, target_os = "macos"))]
                Some("--background") => background = true,
                Some("--exit-on-close") => exit_on_close = true,
                Some("--hover") => hover = true,
                Some("--offset") => offset = value()?.to_string_lossy().parse()?,
                Some("--vertical") => vertical = true,
                _ => return Err(format!("Unknown option {}", flag.to_string_lossy()).into()),
            }
        }
        if scan && (hover || !archives.is_empty() || !query.is_empty() || report.is_some()) {
            return Err("Use --scan with a profile or library.".into());
        }
        if background
            && (exit_on_close
                || hover
                || scan
                || !archives.is_empty()
                || !query.is_empty()
                || report.is_some())
        {
            return Err("Use --background on its own.".into());
        }
        let writable = library.is_none();
        if !writable && !archives.is_empty() {
            return Err("Cannot import into an external library.".into());
        }
        let library = library.unwrap_or_else(|| root.join("dictionaries"));
        #[cfg(any(windows, target_os = "macos"))]
        if replay.is_some() && (!archives.is_empty() || !query.is_empty()) {
            return Err("Use OCR image replay on its own.".into());
        }
        Ok(Self {
            #[cfg(any(windows, target_os = "macos"))]
            replay,
            scan,
            background,
            exit_on_close,
            writable,
            archives,
            root,
            library,
            profile,
            query,
            report,
            import_settings,
            hover,
            offset,
            vertical,
        })
    }

    pub fn forwardable(&self) -> bool {
        self.import_settings.is_none()
            && self.writable
            && self.archives.is_empty()
            && self.report.is_none()
            && !self.hover
    }
    pub fn migrate(&self) -> Result<()> {
        if let Some(source) = &self.import_settings {
            legacy::import(source, &self.root)?;
        }
        Ok(())
    }
    pub fn web_data(&self) -> PathBuf {
        self.root.join("webview")
    }
}

fn save(path: &Path, data: &Value) -> Result<()> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing parent directory")?)?;
    serde_json::to_writer(&mut file, data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub mod anki;
mod audio;
mod bundle;
mod catalog;
pub use audio::Playback;
pub mod history;
mod legacy;
mod login;
mod models;
mod profiles;
pub use profiles::{DisplayPrefs, LookupPrefs};
struct Desktop {
    anki: anki::Queue,
    history: history::History,
    paddle_installed: bool,
    translation_defaults: wordcel_web::translation::Settings,
    images: wordcel_web::media::Images,
    search: Search,
    profiles: IndexSet<String>,
    active: String,
    settings: Value,
    settings_path: PathBuf,
}

fn previous_span<'a>(
    visit: Option<&'a (String, usize, usize)>,
    text: &str,
) -> Option<(&'a str, usize, usize)> {
    let (sentence, start, end) = visit?;
    if start >= end
        || end - start != text.chars().count()
        || !sentence
            .chars()
            .skip(*start)
            .take(end - start)
            .eq(text.chars())
    {
        return None;
    }
    Some((sentence, *start, *end))
}

impl Desktop {
    fn open(options: &Options) -> Result<Self> {
        fs::create_dir_all(&options.root)?;
        let settings_path = options.root.join("settings.json");
        let settings: Value = match fs::read(&settings_path) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
            Err(e) => return Err(e.into()),
        };
        #[cfg(windows)]
        let settings = {
            let mut settings = settings;
            if options.writable
                && ProjectDirs::from("org", "Wordcel", "Wordcel Rust Dev")
                    .is_some_and(|dirs| dirs.data_local_dir() == options.root)
            {
                legacy::restore_labels(&mut settings);
            }
            settings
        };
        let preferred = options
            .profile
            .as_deref()
            .or_else(|| settings["startup"].as_str().filter(|id| !id.is_empty()))
            .or_else(|| settings["active"].as_str())
            .unwrap_or("ja");
        if options.writable {
            wordcel_web::inventory::recover_library(&options.library)?;
        }
        let library = Library::open(&options.library, settings["dictionaries"].get(preferred))?;
        let saved = |key: &str| {
            settings[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
        };
        let mut profiles: IndexSet<String> = saved("profileOrder").collect();
        if profiles.is_empty() {
            profiles.extend(library.packs.iter().map(|p| p.value("language").to_owned()));
            profiles.extend(["ja".to_owned(), "tr".into(), "en".into()]);
            profiles.extend(saved("custom"));
        }
        profiles.retain(|id| settings["deleted"][id] != true);
        let active = preferred.to_owned();
        profiles.insert(active.clone());
        let mut search = Search::new(library);
        if search.library.packs.iter().any(|p| {
            p.value("language") == "tr"
                && (p.enabled || settings["profiles"][&active]["searchAll"] == true)
        }) {
            search.prepare_turkish()?;
        }
        let translation_defaults = if options.writable {
            wordcel_web::translation::managed::defaults(&model_directory()?)
        } else {
            Default::default()
        };
        Ok(Self {
            #[cfg(any(windows, target_os = "macos"))]
            paddle_installed: wordcel_web::ocr::paddle::installed(),
            #[cfg(not(any(windows, target_os = "macos")))]
            paddle_installed: false,
            translation_defaults,
            anki: Default::default(),
            history: history::History::new(&settings),
            images: Default::default(),
            search,
            profiles,
            active,
            settings,
            settings_path,
        })
    }

    fn dictionaries(&self) -> Vec<Value> {
        self.search
            .library
            .packs
            .iter()
            .map(|p| {
                json!({
                    "id":p.value("resource_id"),"title":p.value("title"),
                    "language":p.value("language"),"enabled":p.enabled,"bytes":fs::metadata(&p.path).ok().map(|m|m.len())
                })
            })
            .collect()
    }

    fn reload(&mut self, directory: &Path, preferences: Option<Value>) -> Result<()> {
        let library = Library::open(
            directory,
            preferences
                .as_ref()
                .or_else(|| self.settings["dictionaries"].get(&self.active)),
        )?;
        if library
            .packs
            .iter()
            .any(|p| p.value("language") == "tr" && (p.enabled || self.search_all()))
        {
            self.search.prepare_turkish()?;
        }
        if let Some(value) = preferences {
            let source = self.language(&self.active);
            let ids: IndexSet<_> = library
                .packs
                .iter()
                .filter(|p| p.value("language") == source)
                .map(|p| p.value("resource_id"))
                .collect();
            for key in ["disabled", "order"] {
                let values = value[key].as_array().ok_or("Missing preferences")?;
                let keys: IndexSet<_> = values.iter().filter_map(Value::as_str).collect();
                if keys.len() != values.len()
                    || !keys.is_subset(&ids)
                    || (key == "order" && keys.len() != ids.len())
                {
                    return Err("Dictionary list changed.".into());
                }
            }
            let mut next = self.settings.clone();
            next["dictionaries"][&self.active] = value;
            save(&self.settings_path, &next)?;
            self.settings = next;
        }
        if !self.settings["profileOrder"].is_array() {
            self.profiles
                .extend(library.packs.iter().map(|p| p.value("language").to_owned()));
        }
        self.profiles
            .retain(|id| self.settings["deleted"][id] != true || *id == self.active);
        self.search.library = library;
        Ok(())
    }

    fn preset(&mut self, language: &str, name: &str, layout: Option<Layout>) -> Result<Value> {
        if language != self.active {
            return Err("Profile changed.".into());
        }
        let mut settings = self.settings.clone();
        let profile = &mut settings["layouts"][language];
        if profile.is_null() {
            *profile = json!({"selected":"","presets":{}});
        }
        if let Some(layout) = layout {
            if name.trim().is_empty() {
                return Err("Name the layout.".into());
            }
            profile["presets"][name] = serde_json::to_value(layout)?;
        } else if !name.is_empty() && profile["presets"].get(name).is_none() {
            return Err("Layout no longer exists.".into());
        }
        profile["selected"] = name.into();
        save(&self.settings_path, &settings)?;
        self.settings = settings;
        Ok(self.settings["layouts"][language].clone())
    }

    fn search_all(&self) -> bool {
        self.settings["profiles"][&self.active]["searchAll"] == true
    }

    fn accepts(&self, profile: &str) -> bool {
        profile == self.active || (self.search_all() && self.profiles.contains(profile))
    }

    fn lookup(
        &mut self,
        id: u64,
        text: &str,
        profile: &str,
        preview: bool,
        offset: usize,
        vertical: bool,
        restored: Option<(String, usize, usize)>,
        preferred: Option<&str>,
    ) -> Result<Value> {
        if profile != self.active {
            return Err("Profile changed.".into());
        }
        if text.chars().count() > 2000 {
            return Err("Enter at most 2,000 characters.".into());
        }
        let context = if preview {
            None
        } else {
            previous_span(restored.as_ref(), text)
        };
        let mut owner = profile.to_owned();
        let mut matches = Vec::new();
        let mut found = self.find(text, profile, preview, offset, vertical, context)?;
        if self.search_all() && !preview && restored.is_none() {
            if !found.2.entries.is_empty() {
                matches.push(owner.clone());
            }
            let prefs = &self.settings["dictionaries"];
            for other in self.profiles.clone() {
                if other == profile {
                    continue;
                }
                self.search.library.configure(prefs.get(&other));
                let candidate = self.find(text, &other, false, 0, false, None);
                let Ok(candidate) = candidate else { continue };
                if candidate.2.entries.is_empty() {
                    continue;
                }
                if matches.is_empty() || preferred == Some(other.as_str()) {
                    found = candidate;
                    owner = other.clone();
                }
                matches.push(other);
            }
            self.search.library.configure(prefs.get(&owner));
        }
        let (start, end, result) = found;
        let (text, start, end) = context.unwrap_or((text, start, end));
        let auto_translate = !preview && context.is_none() && {
            let settings = self.translation_for(&owner);
            settings.enabled
                && ((settings.auto_sentences && sentence(text))
                    || (settings.auto_miss && result.entries.is_empty() && result.kanji.is_empty()))
        };
        let page = self.present(id, text, preview, start, end, result, None, &owner);
        if owner != profile {
            self.search
                .library
                .configure(self.settings["dictionaries"].get(profile));
        }
        let mut page = page?;
        if auto_translate {
            page["autoTranslate"] = true.into();
        }
        if matches.len() > 1 || owner != profile {
            page["matches"] = json!(matches);
        }
        Ok(page)
    }

    fn find(
        &self,
        text: &str,
        id: &str,
        preview: bool,
        offset: usize,
        vertical: bool,
        context: Option<(&str, usize, usize)>,
    ) -> Result<(usize, usize, wordcel_web::search::SearchResult)> {
        let partner = self.partner(id);
        let profile = self.language(id);
        let (start, end, result) = if preview {
            let mut hit = Hit::at(text, profile, offset, vertical).ok_or("Point at a word.")?;
            let result = hit.resolve(&self.search, 25, profile == "tr")?;
            (hit.start, hit.end, result)
        } else {
            let result = self.search.query(
                text,
                profile,
                partner,
                wordcel_web::search::Query {
                    source: None,
                    exact_only: sentence(text),
                    romaji: true,
                    max_length: 25,
                    morphology: profile == "tr",
                    context,
                },
            )?;
            let start = text.chars().take_while(|c| c.is_whitespace()).count();
            let length = if result.matched_length > 0 {
                result.matched_length
            } else {
                result.text.chars().count()
            };
            (start, start + length, result)
        };
        Ok((start, end, result))
    }

    fn translation_for(&self, profile: &str) -> wordcel_web::translation::Settings {
        match self.settings["translation"].get(profile) {
            Some(value) => serde_json::from_value(value.clone()).unwrap_or_default(),
            None => self.translation_defaults.clone(),
        }
    }
    fn anki_settings(&self) -> anki::Settings {
        self.anki_for(&self.active)
    }
    fn anki_for(&self, profile: &str) -> anki::Settings {
        serde_json::from_value(self.settings["profiles"][profile]["anki"].clone())
            .unwrap_or_default()
    }
    fn present(
        &mut self,
        id: u64,
        text: &str,
        preview: bool,
        start: usize,
        end: usize,
        result: wordcel_web::search::SearchResult,
        snapshot: Option<Arc<image::DynamicImage>>,
        owner: &str,
    ) -> Result<Value> {
        let shown = if preview {
            text.chars().skip(start).take(end - start).collect()
        } else {
            result.text.clone()
        };
        let token = self.history.prepare(|| {
            wordcel_web::history::Visit::new(
                &result.source,
                &shown,
                text,
                start,
                end,
                &result.entries,
            )
        });
        let mut uris = Default::default();
        let display = self.display_prefs(owner);
        let (full, recordings) = render::render(&result, &mut uris, display.headword_furigana);
        let images = self.images.resolve(&self.search.library, uris);
        let mut data = json!({"version":1,"type":"result","id":id,"text":shown,"source":result.source,"target":result.target,
            "display":display,"token":token,"context":text,"span":[start,end],"entries":result.entries,"kanji":result.kanji,"full":full,"images":images,
            "owner":owner,"selectionLookup":self.settings["profiles"][owner]["selection"]==true});
        data["recordings"] = json!(recordings);
        if owner != self.active {
            data["otherAudio"] = self.recordings_for(owner);
            data["otherTranslation"] = json!(self.translation_for(owner).enabled);
        }
        let anki = self.anki_for(owner);
        if anki.enabled && anki.valid() && !result.entries.is_empty() {
            data["ankiToken"] = json!(self.anki.remember(anki::Page {
                entries: result.entries,
                kanji: result.kanji,
                images,
                snapshot,
                sentence: text.into(),
                form: shown,
                profile: owner.to_owned(),
                parent: self.active.clone()
            }));
        }
        Ok(data)
    }
}

pub fn serve(
    mut options: Options,
    inbox: Receiver<Action>,
    commands: Sender<Action>,
    proxy: EventLoopProxy<Message>,
) -> Result<()> {
    let mut app = Desktop::open(&options)?;
    app.history
        .start(options.root.join("history.sqlite3"), proxy.clone());
    let mut job: Option<Arc<AtomicBool>> = None;
    let mut audio = audio::Worker::default();
    let mut translator: Option<(ureq::Agent, Arc<AtomicBool>)> = None;
    let manager = Arc::new(wordcel_web::translation::managed::Manager::default());
    let models = model_directory()?;
    let manage_models = options.writable && options.root.join("translation") == models;
    let timing = std::env::var("WORDCEL_TIMING").as_deref() == Ok("1");
    let fixture = match std::env::var("WORDCEL_ANKI_PROBE") {
        Ok(nonce) if options.report.is_some() && !options.writable => {
            Some(app.anki_settings().probe(&nonce)?)
        }
        _ => None,
    };
    let mut closing = false;
    for action in inbox {
        if matches!(&action, Action::TranslationSettings { owner, .. }
            | Action::AudioSources { owner, .. } | Action::AnkiSettings { owner, .. }
            if owner != &app.active)
        {
            continue;
        }
        if matches!(
            action,
            Action::CancelTranslation
                | Action::Translate { .. }
                | Action::TranslationSettings { .. }
                | Action::Close
        ) || matches!(&action, Action::Profile { operation, .. } if operation != "popup")
        {
            if let Some((agent, cancel)) = translator.take() {
                cancel.store(true, Ordering::Release);
                agent.shutdown();
            }
            if matches!(action, Action::Close | Action::TranslationSettings { .. }) {
                manager.stop();
            }
        }
        let data = match action {
            Action::Copy { text } => {
                if !text.is_empty() {
                    if let Err(e) = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                        eprintln!("Copy: {e}");
                    }
                }
                continue;
            }
            Action::Close | Action::CancelJob => {
                closing |= matches!(action, Action::Close);
                if let Some(cancel) = &job {
                    cancel.store(true, Ordering::Relaxed);
                } else if closing {
                    drop(app.anki);
                    drop(app.history);
                    let _ = proxy.send_event(Message::Close);
                    break;
                }
                continue;
            }
            Action::Refresh(ready) => {
                let _ = ready.send(app.reload(&options.library, None).is_ok());
                continue;
            }
            Action::Remove { ref owner, .. }
            | Action::Preferences { ref owner, .. }
            | Action::DictionaryUpdates { ref owner, .. }
            | Action::DownloadDictionary { ref owner, .. }
            | Action::Archives {
                owner: Some(ref owner),
                ..
            } if owner != &app.active => {
                json!({"version":1,"type":"preferences","error":"Profile changed."})
            }
            Action::Remove { id, .. }
                if options.writable
                    && job.is_none()
                    && app.search.library.packs.iter().any(|p| {
                        p.value("resource_id") == id
                            && p.value("language") == app.language(&app.active)
                    }) =>
            {
                let cancel = Arc::new(AtomicBool::new(false));
                job = Some(cancel.clone());
                let directory = options.library.clone();
                let sender = commands.clone();
                std::thread::spawn(move || {
                    let refresh = || -> Result<()> {
                        let (reply, ready) = std::sync::mpsc::channel();
                        sender
                            .send(Action::Refresh(reply))
                            .map_err(|_| "Reader closed")?;
                        if !ready.recv()? {
                            return Err("Could not release dictionary readers.".into());
                        }
                        Ok(())
                    };
                    let error = wordcel_web::inventory::remove(&directory, &id, refresh, || {
                        cancel.load(Ordering::Relaxed)
                    })
                    .err()
                    .map(|e| {
                        eprintln!("Dictionary removal: {e}");
                        if cancel.load(Ordering::Relaxed) {
                            "Removal cancelled.".into()
                        } else {
                            "Could not remove dictionary.".into()
                        }
                    });
                    let _ = sender.send(Action::JobDone(error));
                });
                json!({"version":1,"type":"import","busy":true,"removing":true})
            }
            Action::Archives { owner, paths, id } if options.writable && job.is_none() => {
                let source = owner.map(|id| app.language(&id).to_owned());
                let selected = match &id {
                    Some(identity) => {
                        let Some(pack) = app.search.library.packs.iter().find(|pack| {
                            pack.value("resource_id") == identity
                                && pack.value("language") == app.language(&app.active)
                        }) else {
                            continue;
                        };
                        Some(pack.clone())
                    }
                    None => None,
                };
                let cancel = Arc::new(AtomicBool::new(false));
                job = Some(cancel.clone());
                let directory = options.library.clone();
                let sender = commands.clone();
                std::thread::spawn(move || {
                    let mut error = None;
                    for path in paths {
                        if let Err(e) = wordcel_web::import::install(
                            &path,
                            &directory,
                            source.as_deref(),
                            selected.as_ref(),
                            || cancel.load(Ordering::Relaxed),
                        ) {
                            eprintln!("Dictionary import: {e}");
                            error = Some(if cancel.load(Ordering::Relaxed) {
                                "Import cancelled.".into()
                            } else if id.is_some()
                                || e.to_string()
                                    == "Dictionary language does not match this profile."
                            {
                                e.to_string()
                            } else {
                                format!(
                                    "Could not import {}.",
                                    path.file_name().unwrap_or_default().to_string_lossy()
                                )
                            });
                            break;
                        }
                    }
                    let _ = sender.send(Action::JobDone(error));
                });
                json!({"version":1,"type":"import","busy":true})
            }
            Action::DictionaryUpdates { requested, .. } if options.writable => {
                if job.is_some() {
                    json!({"version":1,"type":"updates","error":"Another transfer is running."})
                } else {
                    let directory = options.library.clone();
                    let packs = app
                        .search
                        .library
                        .packs
                        .iter()
                        .filter(|p| p.value("language") == app.language(&app.active))
                        .cloned()
                        .collect();
                    let cancel = Arc::new(AtomicBool::new(false));
                    job = Some(cancel.clone());
                    let sender = commands.clone();
                    let install = requested.is_some();
                    std::thread::spawn(move || {
                        let rows = catalog::updates(packs, &directory, requested, &cancel);
                        let _ = sender.send(Action::UpdatesDone { rows, install });
                    });
                    json!({"version":1,"type":"updates","busy":true,"install":install})
                }
            }
            Action::UpdatesDone { rows, install } => {
                let cancelled = job.take().is_some_and(|c| c.load(Ordering::Acquire));
                if closing {
                    let _ = commands.send(Action::Close);
                    continue;
                }
                let error = if install {
                    app.reload(&options.library, None)
                        .err()
                        .map(|e| e.to_string())
                } else {
                    None
                };
                json!({"version":1,"type":"updates","install":install,"rows":rows,"cancelled":cancelled,"error":error,"packs":app.dictionaries(),"language":app.active,"profiles":app.descriptions(),"languages":app.profiles.iter().collect::<Vec<_>>()})
            }
            Action::DownloadDictionary { id, .. } if options.writable => {
                let item = wordcel_web::inventory::recommendations(app.language(&app.active))
                    .into_iter()
                    .find(|d| d.identity() == id);
                if job.is_some() {
                    json!({"version":1,"type":"download","error":"Another transfer is running."})
                } else if let Some(item) = item {
                    let directory = options.library.clone();
                    let cancel = Arc::new(AtomicBool::new(false));
                    job = Some(cancel.clone());
                    let sender = commands.clone();
                    let events = proxy.clone();
                    std::thread::spawn(move || {
                        let result = catalog::download(&item, &directory, &cancel, |bytes| {
                            let _ = events.send_event(Message::Result(
                                json!({"version":1,"type":"download","busy":true,"bytes":bytes}),
                            ));
                        });
                        let _ =
                            sender.send(Action::DownloadDone(result.err().map(|e| e.to_string())));
                    });
                    json!({"version":1,"type":"download","busy":true})
                } else {
                    json!({"version":1,"type":"download","error":"Choose a dictionary for this profile."})
                }
            }
            Action::DownloadDone(error) => {
                job = None;
                if closing {
                    let _ = commands.send(Action::Close);
                    continue;
                }
                let error = error.or_else(|| {
                    app.reload(&options.library, None)
                        .err()
                        .map(|e| e.to_string())
                });
                json!({"version":1,"type":"download","error":error,"packs":app.dictionaries(),"language":app.active,"profiles":app.descriptions(),"languages":app.profiles.iter().collect::<Vec<_>>()})
            }
            Action::BundleFile { path, export } if options.writable => {
                if job.is_some() {
                    json!({"version":1,"type":"bundle","error":"Another transfer is running."})
                } else {
                    let directory = options.library.clone();
                    let cancel = Arc::new(AtomicBool::new(false));
                    job = Some(cancel.clone());
                    let sender = commands.clone();
                    std::thread::spawn(move || {
                        let error = bundle::transfer(&directory, &path, export, &cancel)
                            .err()
                            .map(|e| e.to_string());
                        let _ = sender.send(Action::BundleDone { export, error });
                    });
                    json!({"version":1,"type":"bundle","busy":true,"export":export})
                }
            }
            Action::BundleDone { export, mut error } => {
                job = None;
                if closing {
                    let _ = commands.send(Action::Close);
                    continue;
                }
                if !export && error.is_none() {
                    if let Err(e) = app.reload(&options.library, None) {
                        error = Some(e.to_string())
                    }
                }
                json!({"version":1,"type":"bundle","export":export,"error":error,"packs":app.dictionaries(),"language":app.active,"profiles":app.descriptions(),"languages":app.profiles.iter().collect::<Vec<_>>()})
            }
            Action::ModelRemove { profile } if manage_models => {
                let result = if job.is_some() {
                    Err("Another import is running.".into())
                } else if app
                    .profiles
                    .iter()
                    .any(|id| app.translation_for(id).profile == profile)
                {
                    Err("Choose a different model in all profiles first.".into())
                } else {
                    models::remove(&models, &profile)
                };
                json!({"version":1,"type":"translationModels","items":models::choices(&models),"error":result.err().map(|e|e.to_string())})
            }
            request @ (Action::ModelFile(_) | Action::ModelDownload { .. }) if manage_models => {
                if job.is_some() {
                    json!({"version":1,"type":"translationModels","error":"Another import is running."})
                } else {
                    let cancel = Arc::new(AtomicBool::new(false));
                    job = Some(cancel.clone());
                    let root = models.clone();
                    let sender = commands.clone();
                    let events = proxy.clone();
                    std::thread::spawn(move || {
                        let mut percent = 0;
                        let progress = |bytes: u64, total: u64| {
                            let value = bytes.saturating_mul(100) / total.max(1);
                            if value != percent {
                                percent = value;
                                let data = json!({"version":1,"type":"translationModels","progress":percent});
                                let _ = events.send_event(Message::Result(data));
                            }
                        };
                        let result = match request {
                            Action::ModelFile(path) => {
                                models::install(&root, &path, &cancel, progress)
                            }
                            Action::ModelDownload { profile, backend } => {
                                models::download(&root, &profile, &backend, &cancel, progress)
                            }
                            _ => unreachable!(),
                        };
                        let _ = sender.send(Action::ModelDone(result.map_err(|e| e.to_string())));
                    });
                    json!({"version":1,"type":"translationModels","progress":0})
                }
            }
            Action::ModelDone(result) if !closing => {
                job = None;
                match result {
                    Ok(id) => {
                        json!({"version":1,"type":"translationModels","items":models::choices(&models),"selected":id})
                    }
                    Err(error) => json!({"version":1,"type":"translationModels","error":error}),
                }
            }
            Action::ModelDone(_) => {
                job = None;
                let _ = commands.send(Action::Close);
                continue;
            }
            Action::JobDone(mut error) => {
                job = None;
                if closing {
                    drop(app.anki);
                    drop(app.history);
                    let _ = proxy.send_event(Message::Close);
                    break;
                }
                if let Err(e) = app.reload(&options.library, None) {
                    eprintln!("Reload: {e}");
                    error = Some("Could not reload dictionaries.".into());
                }
                json!({"version":1,"type":"import","busy":false,"packs":app.dictionaries(),"error":error,"profiles":app.descriptions(),"language":app.active,"languages":app.profiles.iter().collect::<Vec<_>>()})
            }
            Action::Preferences {
                order, disabled, ..
            } if options.writable && job.is_none() => {
                let error = app
                    .reload(
                        &options.library,
                        Some(json!({"order":order,"disabled":disabled})),
                    )
                    .err()
                    .map(|e| {
                        eprintln!("Dictionary preferences: {e}");
                        "Could not save dictionary settings."
                    });
                json!({"version":1,"type":"preferences","error":error,"packs":app.dictionaries(),
                    "languages":app.profiles.iter().collect::<Vec<_>>()})
            }
            #[cfg(any(windows, target_os = "macos"))]
            Action::Scanned(selection) => {
                let generation = selection.as_ref().map_or(0, |s| s.generation);
                let resolve = || -> Result<Value> {
                    let selected = selection?;
                    let mut hit = selected.hit();
                    let result = hit.resolve(&app.search, 25, hit.language == "tr")?;
                    if generation != 0 && result.entries.is_empty() && result.kanji.is_empty() {
                        return Ok(json!({"miss":true}));
                    }
                    let mut data = app.present(
                        1,
                        hit.text,
                        true,
                        hit.start,
                        hit.end,
                        result,
                        selected.snapshot.clone(),
                        &app.active.clone(),
                    )?;
                    data["profile"] = json!(app.active);
                    data["anchor"] = selected.anchor.into();
                    Ok(data)
                };
                let mut data =
                    resolve().unwrap_or_else(|e| json!({"version":1,"id":1,"error":e.to_string()}));
                data["generation"] = generation.into();
                data["type"] = "scan".into();
                data
            }
            #[cfg(any(windows, target_os = "macos"))]
            Action::Shortcuts { owner, bindings } => {
                let mut next = app.settings.clone();
                next["shortcuts"][&app.active] = json!(bindings);
                let error = if owner != app.active {
                    Some("Profile changed.")
                } else if save(&app.settings_path, &next).is_err() {
                    Some("Could not save shortcuts.")
                } else {
                    app.settings = next;
                    None
                };
                json!({"version":1,"type":"shortcuts","shortcuts":app.settings["shortcuts"][&app.active],"error":error})
            }
            #[cfg(any(windows, target_os = "macos"))]
            Action::RememberSize(size) => {
                let mut next = app.settings.clone();
                next["cornerSize"] = json!(size);
                if save(&app.settings_path, &next).is_ok() {
                    app.settings = next;
                }
                continue;
            }
            #[cfg(any(windows, target_os = "macos"))]
            Action::RememberRegion(region) => {
                let mut next = app.settings.clone();
                next["hoverRegion"] = json!(region);
                if save(&app.settings_path, &next).is_ok() {
                    app.settings = next;
                    continue;
                }
                json!({"version":1,"type":"keys","error":"Could not save hover area."})
            }
            #[cfg(any(windows, target_os = "macos"))]
            Action::ScanKeys {
                language,
                keys,
                startup,
            } => {
                let mut next = app.settings.clone();
                next["scanKeys"][&language] = json!(keys);
                next["hoverStartup"] = json!(startup);
                if language != app.active || !keys.valid() {
                    json!({"version":1,"type":"keys","error":"Choose different keys."})
                } else if save(&app.settings_path, &next).is_err() {
                    json!({"version":1,"type":"keys","error":"Could not save keys."})
                } else {
                    app.settings = next;
                    json!({"version":1,"type":"keys","profile":language,"keys":keys,"hoverStartup":startup})
                }
            }
            #[cfg(any(windows, target_os = "macos"))]
            Action::Scan {
                language,
                automatic,
            } => {
                let keys = serde_json::from_value::<crate::scan::live::Keys>(
                    app.settings["scanKeys"][&language].clone(),
                )
                .ok()
                .filter(|k| k.valid())
                .unwrap_or_default();
                let _ = proxy.send_event(Message::Live(
                    0,
                    crate::scan::live::Event::Start(
                        app.provider(&language),
                        keys,
                        app.anki_settings().screenshot(),
                        automatic,
                    ),
                ));
                continue;
            }
            Action::CancelTranslation => continue,
            Action::TranslationSettings { mut settings, .. } => {
                let error = if let Err(e) = settings.validate() {
                    Some(e.to_string())
                } else {
                    let mut next = app.settings.clone();
                    next["translation"][&app.active] = json!(settings);
                    if save(&app.settings_path, &next).is_err() {
                        Some("Could not save translation settings.".into())
                    } else {
                        app.settings = next;
                        None
                    }
                };
                json!({"version":1,"type":"translationSettings","translation":app.translation_for(&app.active),"error":error})
            }
            Action::Translate {
                id,
                text,
                source,
                target,
                profile,
            } => {
                let mut settings = app.translation_for(&profile);
                let lang = app.language(&profile);
                let partner = app.partner(&profile);
                if !app.accepts(&profile)
                    || !settings.enabled
                    || text.chars().count() > 2000
                    || !((source == lang && target == partner)
                        || (target == lang && source == partner))
                {
                    json!({"version":1,"type":"translation","id":id,"error":"Check translation languages and text length.","done":true})
                } else {
                    let agent = wordcel_web::translation::agent();
                    let cancelled = Arc::new(AtomicBool::new(false));
                    translator = Some((agent.clone(), cancelled.clone()));
                    let manager = manager.clone();
                    let models = models.clone();
                    let proxy = proxy.clone();
                    std::thread::spawn(move || {
                        let emit = |value: &str, done: bool, error: Option<String>| {
                            let _=proxy.send_event(Message::Result(json!({"version":1,"type":"translation","id":id,"value":value,"done":done,"error":error})));
                        };
                        if let Err(e) = manager.prepare(&models, &mut settings, &cancelled) {
                            emit("", true, Some(e.to_string()));
                            return;
                        }
                        if cancelled.load(Ordering::Acquire) {
                            return;
                        }
                        match wordcel_web::translation::translate(
                            &agent,
                            settings,
                            &text,
                            &source,
                            &target,
                            |s| emit(s, false, None),
                        ) {
                            Ok(value) => emit(&value, true, None),
                            Err(e) => emit("", true, Some(e.to_string())),
                        }
                    });
                    continue;
                }
            }
            Action::AudioPick => continue,
            Action::AudioFile(path) => {
                app.prepare_recordings(path, commands.clone());
                continue;
            }
            Action::AudioReady { profile, result } => {
                if profile != app.active {
                    continue;
                }
                let error = result
                    .and_then(|new| {
                        app.save_recordings(Some(new), None, None)
                            .map_err(|e| e.to_string())
                    })
                    .err();
                if error.is_none() {
                    audio = audio::Worker::default();
                }
                json!({"version":1,"type":"audio","audio":app.recordings(),"error":error})
            }
            Action::AudioSources {
                enabled, playback, ..
            } => {
                let error = app
                    .save_recordings(None, enabled, playback)
                    .err()
                    .map(|e| e.to_string());
                json!({"version":1,"type":"audio","audio":app.recordings(),"error":error})
            }
            Action::Play {
                language,
                profile,
                request,
                term,
                reading,
                source,
            } => {
                let profile = profile.as_deref().unwrap_or(&app.active);
                if !app.accepts(profile) {
                    continue;
                }
                app.play(
                    profile, language, &mut audio, &proxy, request, term, reading, source,
                );
                continue;
            }
            Action::AnkiSettings { mut settings, .. } => {
                let Ok((url, key)) = app
                    .anki_settings()
                    .connection(&settings.endpoint, settings.key.take())
                else {
                    let _ = proxy.send_event(Message::Result(json!({"version":1,"type":"ankiSettings","error":"Use a local AnkiConnect address."})));
                    continue;
                };
                settings.endpoint = url;
                settings.key = key;
                let mut next = app.settings.clone();
                next["profiles"][&app.active]["anki"] = json!(settings);
                let error = if !settings.valid() {
                    Some("Choose a deck, note type and Word field.")
                } else if save(&app.settings_path, &next).is_err() {
                    Some("Could not save Anki settings.")
                } else {
                    app.settings = next;
                    None
                };
                json!({"version":1,"type":"ankiSettings","anki":app.anki_settings().public(),"error":error})
            }
            Action::AnkiBrowse {
                request,
                endpoint,
                key,
                model,
            } => {
                let connection = app.anki_settings().connection(&endpoint, key);
                match connection
                    .and_then(|(url, key)| app.anki.browse(&proxy, url, key, model, request))
                {
                    Ok(()) => continue,
                    Err(e) => {
                        json!({"version":1,"type":"ankiBrowse","request":request,"error":e.to_string()})
                    }
                }
            }
            Action::AnkiCheck { token } => {
                if let Some(owner) = app
                    .anki
                    .owner(token, &app.active)
                    .filter(|p| app.accepts(p))
                {
                    let settings = app.anki_for(owner);
                    if (options.report.is_none() || fixture.is_some())
                        && settings.enabled
                        && settings.valid()
                        && app.anki.check(&proxy, token, settings).is_ok()
                    {
                        continue;
                    }
                }
                json!({"version":1,"type":"ankiStatus","token":token})
            }
            Action::AnkiSave {
                open,
                clip,
                token,
                group,
                selection,
                translation,
                request,
            } => {
                let owner = app
                    .anki
                    .owner(token, &app.active)
                    .filter(|p| app.accepts(p))
                    .unwrap_or(&app.active)
                    .to_owned();
                match app.anki.enqueue(
                    &proxy,
                    app.anki_for(&owner),
                    audio.snapshot(clip),
                    &options.library,
                    app.settings["dictionaries"].get(&owner),
                    &owner,
                    &app.active,
                    token,
                    open,
                    group,
                    selection,
                    translation,
                    request,
                ) {
                    Ok(()) => continue,
                    Err(e) => {
                        json!({"version":1,"type":"ankiSaved","request":request,"error":e.to_string()})
                    }
                }
            }
            Action::HistorySettings { settings } => {
                let mut next = app.settings.clone();
                next["history"] = json!(settings);
                if save(&app.settings_path, &next).is_ok() {
                    app.settings = next;
                    app.history.update(settings);
                    json!({"version":1,"type":"historySettings","settings":app.history.settings})
                } else {
                    json!({"version":1,"type":"history","error":"Could not save history settings."})
                }
            }
            Action::Record { token, mode } => {
                app.history.claim(token, &mode);
                continue;
            }
            Action::ClearHistory => {
                app.history.send(history::Job::Delete(None));
                continue;
            }
            Action::Forget { id } => {
                app.history.send(history::Job::Delete(Some(id)));
                continue;
            }
            Action::Browse {
                revision,
                text,
                language,
                offset,
            } => {
                let q = text.trim();
                let mut bases = vec![];
                if !q.is_empty() && q.chars().count() <= 2000 && !q.chars().any(char::is_whitespace)
                {
                    let source = if language.is_empty() {
                        app.language(&app.active)
                    } else {
                        &language
                    };
                    if let Ok(result) = app.search.query(
                        q,
                        source,
                        app.partner(&app.active),
                        wordcel_web::search::Query {
                            source: Some(source),
                            exact_only: false,
                            romaji: true,
                            max_length: 25,
                            morphology: source == "tr",
                            context: None,
                        },
                    ) {
                        if result.matched_length == q.chars().count() {
                            let max = result
                                .entries
                                .iter()
                                .map(|e| e.lookup_length)
                                .max()
                                .unwrap_or_default();
                            bases = result
                                .entries
                                .into_iter()
                                .filter(|e| e.lookup_length == 0 || e.lookup_length == max)
                                .map(|e| e.term)
                                .collect::<IndexSet<_>>()
                                .into_iter()
                                .collect();
                        }
                    }
                }
                app.history.send(history::Job::Query {
                    revision,
                    text,
                    language,
                    offset,
                    bases,
                });
                continue;
            }
            Action::Login { enabled } => {
                if !login::available(&options) {
                    continue;
                }
                match login::registration(Some(enabled)) {
                    Ok(value) => json!({"version":1,"type":"login","login":value}),
                    Err(_) => {
                        json!({"version":1,"type":"login","login":login::registration(None).unwrap_or(false),"error":"Could not change startup."})
                    }
                }
            }
            Action::Startup { id, preload } => {
                let error = app.startup(&id, preload).err().map(|e| e.to_string());
                json!({"version":1,"type":"startup","preload":app.settings["preload"]!=false,"startup":app.settings["startup"],"error":error})
            }
            Action::Profile {
                id,
                source,
                lookup,
                display,
                operation,
                name,
                target,
            } => {
                let error = app
                    .change_profile(&id, &operation, &name, &target, &source, lookup, display)
                    .err()
                    .map(|e| e.to_string());
                if matches!(operation.as_str(), "popup" | "save") {
                    let mut reply = json!({"version":1,"type":"profileSettings","operation":operation,"language":app.active,"profiles":app.descriptions(),"error":error});
                    if operation == "save" {
                        reply["languages"] = json!(app.profiles.iter().collect::<Vec<_>>());
                    }
                    reply
                } else if operation == "lookup" {
                    json!({"version":1,"type":"lookupSettings","language":app.active,"profiles":app.descriptions(),"scanKeys":app.settings["scanKeys"],"shortcuts":app.settings["shortcuts"][&app.active],"error":error})
                } else {
                    json!({"version":1,"type":"profile","operation":operation,"audio":app.recordings(),"translation":app.translation_for(&app.active),"shortcuts":app.settings["shortcuts"][&app.active],"anki":app.anki_settings().public(),"error":error,"language":app.active,"preload":app.settings["preload"]!=false,"startup":app.settings["startup"],"profiles":app.descriptions(),
                    "languages":app.profiles.iter().collect::<Vec<_>>(),"packs":app.dictionaries(),"layouts":app.settings["layouts"],"scanKeys":app.settings["scanKeys"]})
                }
            }
            Action::Ready | Action::SettingsReady => {
                let settings_only = matches!(action, Action::SettingsReady);
                #[cfg(any(windows, target_os = "macos"))]
                if let Some((path, point)) =
                    (!settings_only).then(|| options.replay.take()).flatten()
                {
                    crate::scan::replay(
                        path,
                        point,
                        app.provider(&app.active),
                        app.anki_settings().screenshot(),
                        commands.clone(),
                    )
                }
                let importing = !settings_only && !options.archives.is_empty();
                if importing {
                    commands
                        .send(Action::Archives {
                            owner: None,
                            paths: std::mem::take(&mut options.archives),
                            id: None,
                        })
                        .map_err(|_| "Import queue closed")?;
                }
                let start_hover = app.settings["hoverStartup"] == true
                    && !importing
                    && !options.scan
                    && !options.hover
                    && options.query.is_empty()
                    && options.report.is_none();
                json!({"version":1,"type":"init","settingsOnly":settings_only,"catalogLanguages":include_str!("dictionary_languages.txt").split_whitespace().collect::<Vec<_>>(),"manageModels":manage_models,"modelChoices":models::choices(&models),"login":login::available(&options).then(||login::registration(None).unwrap_or(false)),"startHover":start_hover,"hoverRegion":app.settings["hoverRegion"],"hoverStartup":app.settings["hoverStartup"],"audio":app.recordings(),"translation":app.translation_for(&app.active),"shortcuts":app.settings["shortcuts"][&app.active],"anki":app.anki_settings().public(),"startScan":options.scan,"history":app.history.settings,"scrollKeys":cfg!(windows),"preload":app.settings["preload"]!=false,"startup":app.settings["startup"],"profiles":app.descriptions(),"scan":cfg!(any(windows,target_os="macos")),"packs":app.dictionaries(),"importing":importing,"writable":options.writable && cfg!(any(windows,target_os="macos")),"language":app.active,"languages":app.profiles.iter().collect::<Vec<_>>(),
                "scanKeys":app.settings["scanKeys"],"layouts":app.settings["layouts"], "initial":options.query,"hover":options.hover,"offset":options.offset,
                "cornerSize":app.settings["cornerSize"],"shortcutPreset":profiles::shortcut_preset(),"vertical":options.vertical,"ankiProbe":fixture.is_some(),"probe":options.report.is_some() && fixture.is_none(),
                "timing":options.report.is_some() || timing})
            }
            Action::Sample { id, profile, word } => {
                if profile != app.active || word.chars().count() > 64 {
                    continue;
                }
                // Render on the lookup worker without recording a visit or allocating an Anki token.
                let mut sample = json!({"version":1,"type":"sample","id":id,"owner":profile});
                if let Ok((_, _, result)) = app.find(&word, &profile, true, 0, false, None) {
                    if !result.entries.is_empty() && result.source == app.language(&profile) {
                        let mut uris = Default::default();
                        let ruby = app.display_prefs(&profile).headword_furigana;
                        let (full, recordings) = render::render(&result, &mut uris, ruby);
                        sample["full"] = json!(full);
                        sample["recordings"] = json!(recordings);
                        sample["entries"] = json!(result.entries);
                        sample["images"] = json!(app.images.resolve(&app.search.library, uris));
                        sample["kanji"] = json!(result.kanji);
                    }
                }
                sample
            }
            Action::Lookup {
                preferred,
                id,
                text,
                language,
                preview,
                offset,
                vertical,
                restored,
            } => app
                .lookup(
                    id,
                    &text,
                    &language,
                    preview,
                    offset,
                    vertical,
                    restored,
                    preferred.as_deref(),
                )
                .unwrap_or_else(
                    |e| json!({"version":1,"type":"result","id":id,"error":e.to_string()}),
                ),
            Action::Preset {
                language,
                name,
                layout,
            } => match app.preset(&language, &name, layout) {
                Ok(saved) => json!({"version":1,"type":"preset","profile":language,"saved":saved}),
                Err(e) => json!({"version":1,"type":"preset","error":e.to_string()}),
            },
            Action::Painted { id, probe, elapsed } => {
                if timing {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_secs_f64();
                    eprintln!("t={now:.6} id={id} web_paint elapsed_ms={elapsed:.3}");
                }
                if let Some(client) = &fixture {
                    if probe == Some(json!("queued")) {
                        client.call("wordcelQueued", json!({}))?;
                    }
                    if probe.is_none() {
                        continue;
                    }
                }
                if id > 0 {
                    if let Some(path) = &options.report {
                        drop(app.anki);
                        drop(app.history);
                        save(path, &probe.ok_or("Missing rendered page report")?)?;
                        let _ = proxy.send_event(Message::Close);
                        return Ok(());
                    }
                }
                continue;
            }
            _ => continue,
        };
        if proxy.send_event(Message::Result(data)).is_err() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn history_uses_original_codepoint_offsets() {
        let visit = ("😀猫です".to_string(), 1, 2);
        assert_eq!(previous_span(Some(&visit), "猫"), Some(("😀猫です", 1, 2)));
        assert!(previous_span(Some(&visit), "犬").is_none());
        assert!(previous_span(Some(&("猫".into(), 2, 1)), "猫").is_none());
    }
    #[test]
    fn preferences_survive_restart_and_reject_stale_lists() -> Result<()> {
        let root = tempfile::tempdir()?;
        let options = Options {
            root: root.path().into(),
            library: root.path().join("dictionaries"),
            #[cfg(any(windows, target_os = "macos"))]
            replay: None,
            scan: false,
            background: false,
            exit_on_close: true,
            writable: true,
            archives: vec![],
            profile: None,
            query: String::new(),
            report: None,
            import_settings: None,
            hover: false,
            offset: 0,
            vertical: false,
        };
        fs::create_dir(&options.library)?;
        for (name, language) in [("A", "ja"), ("B", "ja"), ("C", "en")] {
            let db = Connection::open(options.library.join(format!("{name}.sqlite3")))?;
            db.execute("CREATE TABLE metadata(key TEXT,value TEXT)", [])?;
            db.execute("INSERT INTO metadata VALUES ('title',?1),('resource_id',?1),('language',?2),('schema_version','3')",[name,language])?;
        }
        save(
            &root.path().join("settings.json"),
            &json!({"active":"game","profileOrder":["game"],"profiles":{"game":{"language":"ja"}}}),
        )?;
        let mut named = Desktop::open(&options)?;
        named.reload(&options.library, None)?;
        assert_eq!(named.profiles.iter().collect::<Vec<_>>(), ["game"]);
        assert!(named
            .reload(
                &options.library,
                Some(json!({"order":["A","B","C"],"disabled":[]}))
            )
            .is_err());
        assert!(named
            .reload(
                &options.library,
                Some(json!({"order":["A","B"],"disabled":["C"]}))
            )
            .is_err());
        named.reload(
            &options.library,
            Some(json!({"order":["B","A"],"disabled":["A"]})),
        )?;
        assert_eq!(named.dictionaries().len(), 3);
        assert_eq!(named.search.library.active("en", None), vec![2]);
        drop(named);
        save(
            &root.path().join("settings.json"),
            &json!({"profileOrder":["tr","ja","tr","en"]}),
        )?;
        let mut app = Desktop::open(&options)?;
        assert_eq!(app.profiles.iter().collect::<Vec<_>>(), ["tr", "ja", "en"]);
        let prefs = json!({"order":["B","A"],"disabled":["B"]});
        app.reload(&options.library, Some(prefs))?;
        let expected = app.dictionaries();
        assert_eq!(expected[0]["id"], "B");
        assert_eq!(expected[0]["enabled"], false);
        assert_eq!(app.search.library.active("ja", None), vec![1]);
        assert!(app
            .reload(&options.library, Some(json!({"order":["A"],"disabled":[]})))
            .is_err());
        assert_eq!(Desktop::open(&options)?.dictionaries(), expected);
        app.change_profile(
            "ja",
            "duplicate",
            " Game ",
            "tr",
            "ja",
            LookupPrefs {
                selection: true,
                automatic: true,
                all: true,
                ..Default::default()
            },
            Default::default(),
        )?;
        let copy = app.active.clone();
        assert_eq!(app.settings["profiles"][&copy]["name"], "Game");
        assert_eq!(app.language(&copy), "ja");
        assert_eq!(app.partner(&copy), "tr");
        assert_eq!(app.dictionaries(), expected);
        app.reload(
            &options.library,
            Some(json!({"order":["A","B"],"disabled":[]})),
        )?;
        let mut app = Desktop::open(&options)?;
        assert_eq!(app.active, copy);
        assert_eq!(
            app.profiles.iter().collect::<Vec<_>>(),
            ["tr", "ja", "en", copy.as_str()]
        );
        assert_eq!(app.descriptions()[&copy]["selection"], true);
        assert_eq!(app.descriptions()[&copy]["automaticSelection"], true);
        assert_eq!(app.descriptions()["ja"]["selection"], false);
        app.change_profile(
            &copy,
            "lookup",
            "",
            "",
            "",
            LookupPrefs {
                refresh: Some(true),
                ..Default::default()
            },
            Default::default(),
        )?;
        let display = serde_json::from_value(
            json!({"appearance":{"theme":"Dracula"},"previewDefinitions":4}),
        )?;
        app.change_profile(&copy, "popup", "", "", "", Default::default(), display)?;
        let saved = Desktop::open(&options)?;
        assert_eq!(
            saved.descriptions()[&copy]["display"]["appearance"]["theme"],
            "Dracula"
        );
        assert_eq!(saved.display_prefs(&copy).preview_definitions, 4);
        assert_eq!(saved.display_prefs("ja").preview_definitions, 3);
        assert_eq!(saved.descriptions()[&copy]["automaticSelection"], false);
        assert_eq!(saved.descriptions()[&copy]["name"], "Game");
        assert_eq!(saved.partner(&copy), "tr");
        #[cfg(any(windows, target_os = "macos"))]
        assert!(
            serde_json::from_value::<crate::scan::live::Keys>(
                saved.settings["scanKeys"][&copy].clone()
            )?
            .refresh
        );
        assert!(app.search.library.active("ja", None).len() == 2);
        app.change_profile(
            "ja",
            "select",
            "",
            "",
            "ja",
            Default::default(),
            Default::default(),
        )?;
        assert_eq!(app.dictionaries(), expected);
        assert_eq!(app.partner("ja"), "en");
        app.startup(&copy, false)?;
        assert_eq!(Desktop::open(&options)?.active, copy);
        app.startup("", true)?;
        assert_eq!(Desktop::open(&options)?.active, "ja");
        app.startup(&copy, false)?;
        assert!(app
            .change_profile(
                &copy,
                "delete",
                "",
                "",
                "ja",
                Default::default(),
                Default::default()
            )
            .is_err());
        app.change_profile(
            &copy,
            "select",
            "",
            "",
            "",
            Default::default(),
            Default::default(),
        )?;
        app.change_profile(
            &copy,
            "delete",
            "",
            "",
            "ja",
            Default::default(),
            Default::default(),
        )?;
        let mut app = Desktop::open(&options)?;
        assert!(!app.profiles.contains(&copy));
        assert_eq!(app.dictionaries().len(), 3);
        app.change_profile(
            "ja",
            "select",
            "",
            "",
            "",
            Default::default(),
            Default::default(),
        )?;
        app.change_profile(
            "ja",
            "delete",
            "",
            "",
            "ja",
            Default::default(),
            Default::default(),
        )?;
        app.change_profile(
            "tr",
            "select",
            "",
            "",
            "",
            Default::default(),
            Default::default(),
        )?;
        app.change_profile(
            "tr",
            "delete",
            "",
            "",
            "ja",
            Default::default(),
            Default::default(),
        )?;
        assert!(app
            .change_profile(
                "en",
                "delete",
                "",
                "",
                "ja",
                Default::default(),
                Default::default()
            )
            .is_err());
        assert_eq!(Desktop::open(&options)?.active, "en");
        Ok(())
    }
}
