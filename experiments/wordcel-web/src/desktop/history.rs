use super::*;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use wordcel_web::history::{Store, Visit};

#[derive(Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct Settings {
    enabled: bool,
    manual: bool,
    pinned: bool,
    hover: bool,
    delay: f64,
    retention: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            manual: true,
            pinned: true,
            hover: false,
            delay: 0.5,
            retention: 0,
        }
    }
}

pub enum Job {
    Add(Visit, u32),
    Query {
        revision: u64,
        text: String,
        language: String,
        offset: usize,
        bases: Vec<String>,
    },
    Delete(Option<i64>),
    Prune(u32),
    Quit,
}

fn time() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

fn work(job: Job, db: &mut Store) -> Result<Option<Value>> {
    let days = match job {
        Job::Add(visit, days) => {
            db.record(&visit, time())?;
            days
        }
        Job::Delete(id) => {
            db.delete(id, None)?;
            0
        }
        Job::Prune(days) => days,
        Job::Query {
            revision,
            text,
            language,
            offset,
            bases,
        } => {
            let result = db.search(&text, &language, offset, 100, || Ok(bases))?;
            return Ok(Some(
                json!({"version":1,"type":"history","revision":revision,"result":result}),
            ));
        }
        Job::Quit => return Ok(None),
    };
    if days > 0 {
        db.delete(None, Some(time() - f64::from(days) * 86400.))?;
    }
    Ok(Some(json!({"version":1,"type":"historyChanged"})))
}

pub struct History {
    pub settings: Settings,
    token: u64,
    visit: Option<Visit>,
    jobs: Option<Sender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for History {
    fn drop(&mut self) {
        if let Some(tx) = self.jobs.take() {
            let _ = tx.send(Job::Quit);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl History {
    pub fn new(settings: &Value) -> Self {
        Self {
            settings: serde_json::from_value(settings["history"].clone()).unwrap_or_default(),
            token: 0,
            visit: None,
            jobs: None,
            thread: None,
        }
    }

    pub fn start(&mut self, path: PathBuf, proxy: EventLoopProxy<Message>) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.jobs = Some(tx);
        self.thread = Some(std::thread::spawn(move || {
            let mut store = None;
            for job in rx {
                if matches!(job, Job::Quit) {
                    break;
                }
                let run = || -> Result<Option<Value>> {
                    if store.is_none() {
                        store = Some(Store::open(&path)?);
                    }
                    work(job, store.as_mut().unwrap())
                };
                let response = run().unwrap_or_else(|e| {
                    eprintln!("History: {e}");
                    Some(json!({"version":1,"type":"history","error":"History unavailable."}))
                });
                if let Some(data) = response {
                    let _ = proxy.send_event(Message::Result(data));
                }
            }
        }));
        self.prune();
    }
    pub fn send(&self, job: Job) {
        if let Some(tx) = &self.jobs {
            let _ = tx.send(job);
        }
    }
    fn prune(&self) {
        if self.settings.retention > 0 {
            self.send(Job::Prune(self.settings.retention))
        }
    }
    pub fn update(&mut self, settings: Settings) {
        self.settings = settings;
        self.visit = None;
        self.prune();
    }
    pub fn prepare(&mut self, visit: impl FnOnce() -> Visit) -> u64 {
        let visit = self.settings.enabled.then(visit);
        let same_encounter = self
            .visit
            .as_ref()
            .zip(visit.as_ref())
            .is_some_and(|(old, new)| {
                old.language == new.language
                    && old.form == new.form
                    && old.context == new.context
                    && old.start == new.start
                    && old.end == new.end
            });
        if !same_encounter {
            self.token += 1;
        }
        self.visit = visit;
        self.token
    }
    pub fn claim(&mut self, token: u64, mode: &str) {
        let s = &self.settings;
        if token != self.token
            || !s.enabled
            || !match mode {
                "manual" => s.manual,
                "pinned" => s.pinned,
                "hover" => s.hover,
                _ => false,
            }
        {
            return;
        }
        if let Some(v) = self.visit.take() {
            self.send(Job::Add(v, s.retention));
        }
    }
}

#[test]
fn refresh_keeps_unclaimed_encounter_token() {
    let mut history = History::new(&json!({"history":{"enabled":true,"pinned":true}}));
    let visit = || Visit::new("tr", "kitap", "bir kitap", 4, 9, &[]);
    let token = history.prepare(visit);
    assert_eq!(token, history.prepare(visit));
    history.claim(token, "pinned");
    assert!(history.visit.is_none());
    let next = history.prepare(visit);
    assert_ne!(token, next);
    assert_ne!(
        next,
        history.prepare(|| Visit::new("tr", "kitap", "kitap", 0, 5, &[]))
    );
}
