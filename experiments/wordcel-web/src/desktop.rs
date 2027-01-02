use crate::{Action, Message};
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
    pub hover: bool,
    pub offset: usize,
    pub vertical: bool,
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
            hover,
            offset,
            vertical,
        })
    }

    pub fn forwardable(&self) -> bool {
        self.writable && self.archives.is_empty() && self.report.is_none() && !self.hover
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

mod audio;
mod bundle;
mod setup;
pub use audio::{AudioRequest, Playback};
mod login;
mod popup_style;
mod profiles;
pub use profiles::{DisplayPrefs, LookupPrefs};
struct Desktop {
    paddle_installed: bool,
    images: wordcel_web::media::Images,
    search: Search,
    profiles: IndexSet<String>,
    active: String,
    settings: Value,
    settings_path: PathBuf,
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
        let preferred = options
            .profile
            .as_deref()
            .or_else(|| settings["active"].as_str())
            .unwrap_or("ja");
        if options.writable {
            wordcel_web::inventory::recover_library(&options.library)?;
        }
        let library = Library::open_profile(
            &options.library,
            profiles::profile_language(&settings, preferred),
            settings["dictionaries"].get(preferred),
        )?;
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
        }
        profiles.retain(|id| settings["deleted"][id] != true);
        let active = preferred.to_owned();
        profiles.insert(active.clone());
        let mut search = Search::new(library);
        if search.library.packs.iter().any(|p| {
            p.value("language") == "tr" && p.enabled
        }) {
            search.prepare_turkish()?;
        }
        search.prepare_suggestions()?;
        Ok(Self {
            #[cfg(any(windows, target_os = "macos"))]
            paddle_installed: wordcel_web::ocr::paddle::installed(),
            #[cfg(not(any(windows, target_os = "macos")))]
            paddle_installed: false,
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
        let source = profiles::profile_language(&self.settings, &self.active);
        let library = Library::open_profile(
            directory,
            source,
            preferences
                .as_ref()
                .or_else(|| self.settings["dictionaries"].get(&self.active)),
        )?;
        if library
            .packs
            .iter()
            .any(|p| p.value("language") == "tr" && p.enabled)
        {
            self.search.prepare_turkish()?;
        }
        if let Some(value) = preferences {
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
        self.search.prepare_suggestions()?;
        Ok(())
    }

    fn lookup(
        &mut self,
        id: u64,
        text: &str,
        profile: &str,
        preview: bool,
        offset: usize,
        vertical: bool,
        preferred: Option<&str>,
        other_profiles: bool,
        nested: bool,
    ) -> Result<Value> {
        if profile != self.active {
            return Err("Profile changed.".into());
        }
        if text.chars().count() > 2000 {
            return Err("Enter at most 2,000 characters.".into());
        }
        let mut owner = profile.to_owned();
        let mut matches = Vec::new();
        let mut found = self.find(text, profile, preview, offset, vertical, nested)?;
        let preferred = preferred.filter(|id| *id != profile && self.profiles.contains(*id));
        if !preview && (other_profiles || preferred.is_some()) {
            if !found.2.entries.is_empty() {
                matches.push(owner.clone());
            }
            for other in self.profiles.clone() {
                if other == profile || (!other_profiles && preferred != Some(other.as_str())) {
                    continue;
                }
                self.configure_dictionaries(&other);
                let candidate = self.find(text, &other, false, 0, false, nested);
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
            self.configure_dictionaries(&owner);
        }
        let (start, end, result) = found;
        let empty = result.entries.is_empty() && result.kanji.is_empty();
        let page = self.present(id, text, preview, start, end, result, &owner);
        if owner != profile {
            self.configure_dictionaries(profile);
        }
        let mut page = page?;
        if empty && !preview && !text.trim().is_empty() {
            if other_profiles {
                page["otherProfilesEmpty"] = true.into();
            } else if self.profiles.len() > 1 {
                page["offerOtherProfiles"] = true.into();
            }
        }
        if matches.len() > 1 || owner != profile {
            page["matches"] = json!(matches);
        }
        Ok(page)
    }

    fn configure_dictionaries(&mut self, id: &str) {
        self.search.library.configure_profile(
            profiles::profile_language(&self.settings, id),
            self.settings["dictionaries"].get(id),
        );
    }

    fn find(
        &self,
        text: &str,
        id: &str,
        preview: bool,
        offset: usize,
        vertical: bool,
        nested: bool,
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
                    suggestion_limit: Some(self.suggestion_limit(id)),
                    completions: !nested,
                    context: None,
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

    fn present(
        &mut self,
        id: u64,
        text: &str,
        preview: bool,
        start: usize,
        end: usize,
        result: wordcel_web::search::SearchResult,
        owner: &str,
    ) -> Result<Value> {
        let shown = if preview {
            text.chars().skip(start).take(end - start).collect()
        } else {
            result.text.clone()
        };
        let mut uris = Default::default();
        let display = self.display_prefs(owner);
        let (full, recordings) = render::render(&result, &mut uris, true);
        let no_results = !preview
            && !result.text.trim().is_empty()
            && result.entries.is_empty()
            && result.kanji.is_empty()
            && result.suggestions.is_empty()
            && result.analyses.is_empty();
        let images = self.images.resolve(&self.search.library, uris);
        let definition_languages: std::collections::BTreeMap<_, _> = self
            .search
            .library
            .packs
            .iter()
            .filter(|pack| {
                pack.enabled
                    && pack.value("language") == result.source
                    && !pack.value("target_language").is_empty()
            })
            .map(|pack| (pack.value("title"), pack.value("target_language")))
            .collect();
        let mut data = json!({"version":1,"type":"result","id":id,"text":shown,"source":result.source,"target":result.target,
            "display":display,"context":text,"span":[start,end],"entries":result.entries,"kanji":result.kanji,"full":full,"images":images,"definitionLanguages":definition_languages,
            "owner":owner,"selectionLookup":self.settings["profiles"][owner]["selection"]==true});
        data["recordings"] = json!(recordings);
        if no_results {
            data["noResults"] = true.into();
        }
        if owner != self.active {
            data["otherAudio"] = self.recordings_for(owner);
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
    let mut job: Option<Arc<AtomicBool>> = None;
    let mut audio = audio::Worker::default();
    let timing = std::env::var("WORDCEL_TIMING").as_deref() == Ok("1");
    let trace = std::env::var_os("WORDCEL_SMOKE_TRACE").is_some();
    let smoke_setup = options
        .report
        .as_ref()
        .and_then(|_| std::env::var("WORDCEL_SMOKE_SETUP").ok());
    let smoke_voice = options
        .report
        .as_ref()
        .and_then(|_| std::env::var("WORDCEL_SMOKE_VOICE").ok());
    let mut closing = false;
    for action in inbox {
        if matches!(&action, Action::AudioSources { owner, .. } if owner != &app.active) {
            continue;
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
            Action::Archives { owner, paths } if options.writable && job.is_none() => {
                let source = owner.map(|id| app.language(&id).to_owned());
                let total = paths.len();
                let cancel = Arc::new(AtomicBool::new(false));
                job = Some(cancel.clone());
                let directory = options.library.clone();
                let sender = commands.clone();
                std::thread::spawn(move || {
                    let mut errors = Vec::new();
                    let cancelled = || cancel.load(Ordering::Relaxed);
                    for (index, path) in paths.into_iter().enumerate() {
                        if cancelled() {
                            break;
                        }
                        if index > 0 {
                            let _ = sender.send(Action::ArchiveProgress {
                                completed: index,
                                total,
                            });
                        }
                        if let Err(e) = wordcel_web::import::install(
                            &path,
                            &directory,
                            source.as_deref(),
                            None,
                            cancelled,
                        ) {
                            if cancelled() {
                                break;
                            }
                            let file = path.file_name().unwrap_or_default().to_string_lossy();
                            eprintln!("Dictionary import ({file}): {e}");
                            let message = if e.to_string() == "Dictionary language does not match this profile." {
                                "Wrong language for this profile"
                            } else {
                                "Could not install"
                            };
                            errors.push(format!("{message}: {file}"));
                        }
                    }
                    if cancelled() {
                        errors.push("Import cancelled.".into());
                    }
                    let error = (!errors.is_empty()).then(|| errors.join("\n"));
                    let _ = sender.send(Action::JobDone(error));
                });
                json!({"version":1,"type":"import","busy":true,"completed":0,"total":total})
            }
            Action::ArchiveProgress { completed, total } => {
                json!({"version":1,"type":"import","busy":true,"completed":completed,"total":total})
            }
            Action::QuickSetup { language, name } if options.writable => {
                if job.is_some() {
                    json!({"version":1,"type":"setup","error":"Another transfer is running."})
                } else if name.trim().is_empty()
                    || !include_str!("dictionary_languages.txt")
                        .split_whitespace()
                        .any(|code| code == language)
                {
                    json!({"version":1,"type":"setup","error":"Choose a language."})
                } else {
                    let bundled = setup::dictionary(&language);
                    let directory = options.library.clone();
                    let cancel = Arc::new(AtomicBool::new(false));
                    job = Some(cancel.clone());
                    let sender = commands.clone();
                    let present = bundled.as_ref().is_some_and(|item| {
                        app.search
                            .library
                            .packs
                            .iter()
                            .any(|pack| pack.value("resource_id") == item.identity())
                    });
                    std::thread::spawn(move || {
                        let error = bundled.as_ref().filter(|_| !present).and_then(|item| {
                            setup::install(item, &directory, &cancel)
                                .err()
                                .map(|error| error.to_string())
                        });
                        let dictionary = bundled.map(|item| item.identity());
                        let _ = sender.send(Action::SetupDone {
                            language,
                            name,
                            dictionary,
                            error,
                        });
                    });
                    json!({"version":1,"type":"setup","busy":true})
                }
            }
            Action::SetupDone {
                language,
                name,
                dictionary,
                error,
            } => {
                job = None;
                if closing {
                    let _ = commands.send(Action::Close);
                    continue;
                }
                let error = error.or_else(|| {
                    setup::activate(
                        &mut app,
                        &options.library,
                        &language,
                        &name,
                        dictionary.as_deref(),
                    )
                    .err()
                    .map(|error| error.to_string())
                });
                json!({"version":1,"type":"setup","error":error,"audio":app.recordings(),
                    "shortcuts":app.shortcut_bindings(),"language":app.active,
                    "preload":app.settings["preload"]!=false,
                    "profiles":app.descriptions(),"languages":app.profiles.iter().collect::<Vec<_>>(),
                    "packs":app.dictionaries(),"scanKeys":app.settings["scanKeys"]})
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
            Action::JobDone(mut error) => {
                job = None;
                if closing {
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
                    let mut result = hit.resolve(&app.search, 25, hit.language == "tr")?;
                    if hit.language == "tr" && !result.entries.is_empty() {
                        result.suggestions.clear();
                        result.suggestion_glosses.clear();
                    }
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
                json!({"version":1,"type":"shortcuts","shortcuts":app.shortcut_bindings(),"error":error})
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
            #[cfg(target_os = "macos")]
            Action::RememberHoverWidth(width) => {
                let mut next = app.settings.clone();
                next["hoverWidth"] = json!(width);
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
                    crate::scan::live::Event::Start(app.provider(&language), keys, automatic),
                ));
                continue;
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
                        app.save_recordings(Some(new), None, None, false)
                            .map_err(|e| e.to_string())
                    })
                    .err();
                if error.is_none() {
                    audio.stop();
                    audio = audio::Worker::default();
                }
                json!({"version":1,"type":"audio","audio":app.recordings(),"error":error})
            }
            Action::AudioSources {
                preferred,
                playback,
                remove,
                ..
            } => {
                let error = app
                    .save_recordings(None, playback, preferred, remove)
                    .err()
                    .map(|e| e.to_string());
                json!({"version":1,"type":"audio","audio":app.recordings(),"error":error})
            }
            Action::Play {
                profile,
                request,
                audio: action,
            } => {
                let profile = profile.as_deref().unwrap_or(&app.active);
                if !app.profiles.contains(profile) {
                    continue;
                }
                app.play(profile, &mut audio, &proxy, request, action);
                continue;
            }
            Action::StopAudio => {
                audio.stop();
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
            Action::Startup { preload } => {
                let error = app.startup(preload).err().map(|e| e.to_string());
                json!({"version":1,"type":"startup","preload":app.settings["preload"]!=false,"error":error})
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
                    json!({"version":1,"type":"lookupSettings","language":app.active,"profiles":app.descriptions(),"scanKeys":app.settings["scanKeys"],"shortcuts":app.shortcut_bindings(),"error":error})
                } else {
                    json!({"version":1,"type":"profile","operation":operation,"audio":app.recordings(),"shortcuts":app.shortcut_bindings(),"error":error,"language":app.active,"preload":app.settings["preload"]!=false,"profiles":app.descriptions(),
                    "languages":app.profiles.iter().collect::<Vec<_>>(),"packs":app.dictionaries(),"scanKeys":app.settings["scanKeys"]})
                }
            }
            Action::Ready | Action::SettingsReady => {
                let settings_only = matches!(action, Action::SettingsReady);
                #[cfg(any(windows, target_os = "macos"))]
                if let Some((path, point)) =
                    (!settings_only).then(|| options.replay.take()).flatten()
                {
                    crate::scan::replay(path, point, app.provider(&app.active), commands.clone())
                }
                let importing = !settings_only && !options.archives.is_empty();
                if importing {
                    commands
                        .send(Action::Archives {
                            owner: None,
                            paths: std::mem::take(&mut options.archives),
                        })
                        .map_err(|_| "Import queue closed")?;
                }
                let start_hover = app.settings["hoverStartup"] == true
                    && !importing
                    && !options.scan
                    && !options.hover
                    && options.query.is_empty()
                    && options.report.is_none();
                json!({"version":1,"type":"init","settingsOnly":settings_only,"trace":trace,"smokeSetup":smoke_setup,"smokeVoice":smoke_voice,"quickSetup":options.writable && !settings_only && !options.background && !importing && !options.scan && !options.hover && options.report.is_none() && options.query.is_empty() && app.search.library.packs.is_empty() && !app.settings_path.exists(),"catalogLanguages":include_str!("dictionary_languages.txt").split_whitespace().collect::<Vec<_>>(),"login":login::available(&options).then(||login::registration(None).unwrap_or(false)),"startHover":start_hover,"hoverRegion":app.settings["hoverRegion"],"hoverStartup":app.settings["hoverStartup"],"audio":app.recordings(),"shortcuts":app.shortcut_bindings(),"startScan":options.scan,"scrollKeys":cfg!(windows),"preload":app.settings["preload"]!=false,"profiles":app.descriptions(),"scan":cfg!(any(windows,target_os="macos")),"packs":app.dictionaries(),"importing":importing,"writable":options.writable && cfg!(any(windows,target_os="macos")),"language":app.active,"languages":app.profiles.iter().collect::<Vec<_>>(),
                "scanKeys":app.settings["scanKeys"], "initial":options.query,"hover":options.hover,"offset":options.offset,
                "cornerSize":app.settings["cornerSize"],"hoverWidth":app.settings["hoverWidth"],"vertical":options.vertical,"probe":options.report.is_some(),
                "timing":options.report.is_some() || timing})
            }
            Action::Sample { id, profile, word } => {
                if profile != app.active || word.chars().count() > 64 {
                    continue;
                }
                let mut sample = json!({"version":1,"type":"sample","id":id,"owner":profile});
                if let Ok((_, _, mut result)) = app.find(&word, &profile, true, 0, false, false) {
                    if !result.entries.is_empty() && result.source == app.language(&profile) {
                        if result.source == "ja" {
                            let first = &result.entries[0];
                            let (term, reading) = (first.term.clone(), first.reading.clone());
                            result.entries.retain(|entry| entry.term == term && entry.reading == reading);
                            result.kanji.retain(|row| row["character"].as_str().is_some_and(|char| term.contains(char)));
                        }
                        let mut uris = Default::default();
                        let ruby = true;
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
                other_profiles,
                nested,
                id,
                text,
                language,
                preview,
                offset,
                vertical,
            } => app
                .lookup(
                    id,
                    &text,
                    &language,
                    preview,
                    offset,
                    vertical,
                    preferred.as_deref(),
                    other_profiles,
                    nested,
                )
                .unwrap_or_else(
                    |e| json!({"version":1,"type":"result","id":id,"error":e.to_string()}),
                ),
            Action::PopupCss { profile, open } if profile == app.active => {
                let error = if open {
                    app.open_popup_css(&profile)
                        .err()
                        .map(|error| error.to_string())
                } else {
                    None
                };
                json!({"version":1,"type":"popupCss","profile":profile,"styles":app.popup_styles(&profile),"error":error})
            }
            Action::Trace { phase, text } => {
                if trace {
                    eprintln!("wordcel-smoke {}", json!([phase, text]));
                }
                continue;
            }
            Action::Painted { id, probe, elapsed } => {
                if timing {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_secs_f64();
                    eprintln!("t={now:.6} id={id} web_paint elapsed_ms={elapsed:.3}");
                }
                if id > 0 {
                    if let Some(path) = &options.report {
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

    fn options(root: &Path) -> Options {
        Options {
            root: root.into(),
            library: root.join("dictionaries"),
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
            hover: false,
            offset: 0,
            vertical: false,
        }
    }

    #[test]
    fn search_uses_only_the_enabled_dictionaries_of_each_searched_profile() -> Result<()> {
        let root = tempfile::tempdir()?;
        let options = options(root.path());
        fs::create_dir(&options.library)?;
        for (name, language, target, term) in [
            ("Spanish", "es", "en", "casa"),
            ("English", "en", "es", "house"),
            ("Disabled", "en", "es", "ghost"),
        ] {
            let db = Connection::open(options.library.join(format!("{name}.sqlite3")))?;
            db.execute_batch(include_str!("import/schema.sql"))?;
            db.execute(
                "INSERT INTO metadata VALUES ('title',?1),('resource_id',?1),('language',?2),
                     ('target_language',?3),('schema_version','3')",
                [name, language, target],
            )?;
            db.execute(
                "INSERT INTO terms VALUES (1,?1,'',?1,'',?1,0,'','[\"Definition\"]')",
                [term],
            )?;
        }
        save(
            &options.root.join("settings.json"),
            &json!({
                "active":"reader",
                "profileOrder":["reader","english"],
                "profiles":{
                    "reader":{"language":"es","target":"en"},
                    "english":{"language":"en","target":"es"}
                },
                "dictionaries":{"english":{"order":["Disabled","English"],"disabled":["Disabled"]}}
            }),
        )?;

        let mut app = Desktop::open(&options)?;
        let local = app.lookup(1, "casa", "reader", false, 0, false, None, false, false)?;
        assert_eq!(local["entries"][0]["source"], "Spanish");
        assert!(local.get("noResults").is_none());
        let isolated = app.lookup(2, "house", "reader", false, 0, false, None, false, false)?;
        assert_eq!(isolated["entries"], json!([]));
        assert_eq!(isolated["noResults"], true);
        assert_eq!(isolated["offerOtherProfiles"], true);

        let other = app.lookup(3, "house", "reader", false, 0, false, None, true, false)?;
        assert_eq!(other["owner"], "english");
        assert_eq!(other["entries"][0]["source"], "English");
        let disabled = app.lookup(4, "ghost", "reader", false, 0, false, None, true, false)?;
        assert_eq!(disabled["entries"], json!([]));
        assert_eq!(disabled["otherProfilesEmpty"], true);
        assert!(app.search.library.active("en", None).is_empty());
        let preview = app.lookup(5, "casa", "reader", true, 0, false, None, false, false)?;
        assert_eq!(preview["entries"][0]["source"], "Spanish");

        app.change_profile(
            "english",
            "select",
            "",
            "",
            "",
            Default::default(),
            Default::default(),
        )?;
        let switched = app.lookup(6, "house", "english", false, 0, false, None, false, false)?;
        assert_eq!(switched["entries"][0]["source"], "English");
        assert!(app.search.library.active("es", None).is_empty());
        Ok(())
    }

    #[test]
    fn preferences_survive_restart_and_reject_stale_lists() -> Result<()> {
        let root = tempfile::tempdir()?;
        let options = options(root.path());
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
        assert!(named.search.library.active("en", None).is_empty());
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
            json!({"appearance":{"theme":"Dracula"},"cursorCloseMargin":40}),
        )?;
        app.change_profile(&copy, "popup", "", "", "", Default::default(), display)?;
        let saved = Desktop::open(&options)?;
        assert_eq!(
            saved.descriptions()[&copy]["display"]["appearance"]["theme"],
            "Dracula"
        );
        assert_eq!(saved.display_prefs(&copy).cursor_close_margin, 40);
        assert_eq!(saved.display_prefs("ja").cursor_close_margin, 60);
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
        let mut legacy = app.settings.clone();
        legacy["startup"] = json!(copy);
        save(&app.settings_path, &legacy)?;
        assert_eq!(Desktop::open(&options)?.active, "ja");
        app.startup(false)?;
        assert_eq!(Desktop::open(&options)?.settings["preload"], false);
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
