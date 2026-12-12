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
    pub writable: bool,
    archives: Vec<PathBuf>,
    pub root: PathBuf,
    pub library: PathBuf,
    pub profile: Option<String>,
    pub query: String,
    pub report: Option<PathBuf>,
    pub bridge: bool,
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
        let mut archives = vec![];
        let mut profile = None;
        let mut report = None;
        let mut query = String::new();
        let mut bridge = false;
        let mut hover = false;
        let mut offset = 0;
        let mut vertical = false;
        let mut args = std::env::args_os().skip(1);
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or("Missing option value");
            match flag.to_str() {
                Some("--bridge") => {
                    bridge = true;
                    root = value()?.into()
                }
                Some("--data-dir") => root = value()?.into(),
                Some("--import") => archives.push(PathBuf::from(value()?)),
                Some("--library") => library = Some(PathBuf::from(value()?)),
                Some("--profile") => {
                    profile = Some(value()?.into_string().map_err(|_| "Invalid profile")?)
                }
                Some("--query") => query = value()?.into_string().map_err(|_| "Invalid query")?,
                Some("--paint-report") => report = Some(PathBuf::from(value()?)),
                Some("--hover") => hover = true,
                Some("--offset") => offset = value()?.to_string_lossy().parse()?,
                Some("--vertical") => vertical = true,
                _ => return Err(format!("Unknown option {}", flag.to_string_lossy()).into()),
            }
        }
        let writable = !bridge && library.is_none();
        if !writable && !archives.is_empty() {
            return Err("Cannot import into an external library.".into());
        }
        let library = library.unwrap_or_else(|| root.join("dictionaries"));
        Ok(Self {
            writable,
            archives,
            root,
            library,
            profile,
            query,
            report,
            bridge,
            hover,
            offset,
            vertical,
        })
    }

    pub fn web_data(&self) -> PathBuf {
        if self.bridge {
            self.root.clone()
        } else {
            self.root.join("webview")
        }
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

struct Desktop {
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
        let library = Library::open(&options.library, None)?;
        let mut profiles: IndexSet<_> = library
            .packs
            .iter()
            .filter(|p| p.enabled)
            .map(|p| p.value("language").to_owned())
            .collect();
        profiles.extend(["ja".to_owned(), "tr".into(), "en".into()]);
        let active = options
            .profile
            .as_deref()
            .or_else(|| settings["active"].as_str())
            .unwrap_or("ja")
            .to_owned();
        profiles.insert(active.clone());
        let mut search = Search::new(library);
        if !search.library.active("tr", None).is_empty() {
            search.prepare_turkish()?;
        }
        Ok(Self {
            search,
            profiles,
            active,
            settings,
            settings_path,
        })
    }

    fn reload(&mut self, directory: &Path) -> Result<()> {
        let library = Library::open(directory, None)?;
        if !library.active("tr", None).is_empty() {
            self.search.prepare_turkish()?;
        }
        self.profiles.extend(
            library
                .packs
                .iter()
                .filter(|p| p.enabled)
                .map(|p| p.value("language").to_owned()),
        );
        self.search.library = library;
        Ok(())
    }

    fn preset(&mut self, language: &str, name: &str, layout: Option<Layout>) -> Result<Value> {
        if !self.profiles.contains(language) {
            return Err("Unknown profile.".into());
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

    fn lookup(
        &mut self,
        id: u64,
        text: &str,
        profile: &str,
        preview: bool,
        offset: usize,
        vertical: bool,
    ) -> Result<Value> {
        if !self.profiles.contains(profile) {
            return Err("Unknown profile.".into());
        }
        let partner = if profile == "en" { "ja" } else { "en" };
        let chars: Vec<_> = text.chars().collect();
        if chars.len() > 2000 {
            return Err("Enter at most 2,000 characters.".into());
        }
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
        let shown = if preview {
            chars[start..end].iter().collect()
        } else {
            result.text.clone()
        };
        let full = render::render(&result, false);
        let compact = preview.then(|| render::render(&result, true));
        Ok(
            json!({"version":1,"type":"result","id":id,"text":shown,"source":result.source,"target":result.target,
            "context":text,"span":[start,end],"entries":result.entries,"full":full,"preview":compact,
            "selectionLookup":false, "backShortcut":["left",false,false,true,false]}),
        )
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
    let mut closing = false;
    for action in inbox {
        let data = match action {
            Action::Close | Action::CancelImport => {
                closing |= matches!(action, Action::Close);
                if let Some(cancel) = &job {
                    cancel.store(true, Ordering::Relaxed);
                } else if closing {
                    let _ = proxy.send_event(Message::Close);
                    break;
                }
                continue;
            }
            Action::Archives(paths) if options.writable && job.is_none() => {
                let cancel = Arc::new(AtomicBool::new(false));
                job = Some(cancel.clone());
                let directory = options.library.clone();
                let sender = commands.clone();
                std::thread::spawn(move || {
                    let mut error = None;
                    for path in paths {
                        if let Err(e) = wordcel_web::import::import(&path, &directory, None, || {
                            cancel.load(Ordering::Relaxed)
                        }) {
                            eprintln!("Dictionary import: {e}");
                            error = Some(if cancel.load(Ordering::Relaxed) {
                                "Import cancelled.".into()
                            } else {
                                format!(
                                    "Could not import {}.",
                                    path.file_name().unwrap_or_default().to_string_lossy()
                                )
                            });
                            break;
                        }
                    }
                    let _ = sender.send(Action::Imported(error));
                });
                json!({"version":1,"type":"import","busy":true})
            }
            Action::Imported(mut error) => {
                job = None;
                if closing {
                    let _ = proxy.send_event(Message::Close);
                    break;
                }
                if let Err(e) = app.reload(&options.library) {
                    eprintln!("Reload: {e}");
                    error = Some("Could not reload dictionaries.".into());
                }
                json!({"version":1,"type":"import","busy":false,"error":error,"languages":app.profiles.iter().collect::<Vec<_>>()})
            }
            Action::Ready => {
                let importing = !options.archives.is_empty();
                if importing {
                    commands
                        .send(Action::Archives(std::mem::take(&mut options.archives)))
                        .map_err(|_| "Import queue closed")?;
                }
                json!({"version":1,"type":"init","importing":importing,"writable":options.writable && cfg!(any(windows,target_os="macos")),"language":app.active,"languages":app.profiles.iter().collect::<Vec<_>>(),
                "layouts":app.settings["layouts"], "initial":options.query,"hover":options.hover,"offset":options.offset,
                "vertical":options.vertical,"probe":options.report.is_some(),
                "timing":options.report.is_some() || std::env::var("WORDCEL_TIMING").as_deref()==Ok("1")})
            }
            Action::Lookup {
                id,
                text,
                language,
                preview,
                offset,
                vertical,
                ..
            } => app
                .lookup(id, &text, &language, preview, offset, vertical)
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
            Action::Painted { id, probe, .. } => {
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
