use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::mpsc::{sync_channel, SyncSender},
    time::Duration,
};
use wordcel_web::lookup::Entry;

#[derive(Clone, Deserialize, Serialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub endpoint: String,
    pub key: Option<String>,
    deck: String,
    model: String,
    fields: BTreeMap<String, String>,
    tags: Vec<String>,
    allow: bool,
    duplicates: wordcel_web::anki::Duplicates,
}

use wordcel_web::anki::{endpoint, Client};

impl Settings {
    pub(super) fn probe(&self, nonce: &str) -> Result<Client> {
        if nonce.len() != 32
            || self.key.as_deref() != Some(nonce)
            || self.deck != "Test"
            || self.model != "Basic"
            || !self.enabled
            || !self.endpoint.starts_with("http://127.0.0.1:")
            || self.endpoint.contains(":8765/")
        {
            return Err("Missing disposable Anki fixture.".into());
        }
        let client = Client::new(&self.endpoint, self.key.clone(), Duration::from_secs(3))?;
        if client.call("wordcelProbe", json!({}))? != nonce {
            return Err("Anki fixture handshake failed.".into());
        }
        Ok(client)
    }

    pub(super) fn screenshot(&self) -> bool {
        self.enabled && self.fields.values().any(|source| source == "picture")
    }
    pub fn public(&self) -> Value {
        let mut data = json!(self);
        data.as_object_mut().unwrap().remove("key");
        data["hasKey"] = self.key.as_deref().is_some_and(|k| !k.is_empty()).into();
        data
    }

    pub fn connection(
        &self,
        address: &str,
        key: Option<String>,
    ) -> Result<(String, Option<String>)> {
        let url = endpoint(address.trim())?;
        let key = key.or_else(|| {
            (endpoint(&self.endpoint).ok().as_ref() == Some(&url))
                .then(|| self.key.clone())
                .flatten()
        });
        Ok((url, key.filter(|k| !k.is_empty())))
    }

    pub fn valid(&self) -> bool {
        !self.enabled
            || (!self.deck.trim().is_empty()
                && !self.model.trim().is_empty()
                && self.fields.values().any(|v| v == "expression")
                && self.fields.keys().all(|v| !v.trim().is_empty()))
    }
}

pub struct Page {
    pub entries: Vec<Entry>,
    pub kanji: Vec<Value>,
    pub images: std::collections::HashMap<String, String>,
    pub snapshot: Option<Arc<image::DynamicImage>>,
    pub sentence: String,
    pub form: String,
    pub profile: String,
    pub parent: String,
}

struct Job {
    recording: Option<Arc<audio::Recording>>,
    library: PathBuf,
    preferences: Option<Value>,
    page: Arc<Page>,
    group: usize,
    selection: String,
    translation: String,
    settings: Settings,
}

#[derive(Debug)]
enum Outcome {
    Saved(u64),
    Existing(Vec<u64>),
    Opened,
}
fn send(job: Job, timeout: Duration) -> Result<Outcome> {
    let s = job.settings;
    let client = Client::new(&s.endpoint, s.key, timeout)?;
    let page = job.page;
    let note = render::anki::Note::new(&page.entries, job.group).ok_or("Entry unavailable.")?;
    let wordcel_web::anki::Check {
        options,
        recheck,
        existing,
    } = client.check(
        &s.deck,
        &s.model,
        &s.fields,
        &note.expression,
        s.allow,
        &s.duplicates,
    )?;
    if !existing.is_empty() {
        return Ok(Outcome::Existing(existing));
    }
    let mapped = |name: &str| s.fields.values().any(|v| v == name);
    let mut values = note.values(
        &page.sentence,
        &page.form,
        &job.selection,
        &job.translation,
        mapped,
    );
    if mapped("kanji-details") {
        values["kanji-details"] = note.kanji_details(&page.kanji).into();
    }
    if mapped("sentence_furigana") {
        let db = (!page.sentence.is_empty() && page.entries[0].language == "ja")
            .then(|| Library::open(&job.library, job.preferences.as_ref()))
            .transpose()?;
        values["sentence_furigana"] = note.sentence_readings(&page.sentence, db.as_ref())?.into();
    }
    let mut uploaded = render::anki::embed_images(&mut values, |uri| {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let Some(png) = page
            .images
            .get(uri)
            .and_then(|s| s.strip_prefix("data:image/png;base64,"))
        else {
            return Ok(None);
        };
        Ok(Some(client.store_media(&STANDARD.decode(png)?, "png")?))
    })?;
    if mapped("picture") {
        values["picture"] = "".into();
        if let Some(frame) = &page.snapshot {
            use image::codecs::png::{CompressionType, FilterType, PngEncoder};
            let mut png = Vec::new();
            frame.write_with_encoder(PngEncoder::new_with_quality(
                &mut png,
                CompressionType::Fast,
                FilterType::NoFilter,
            ))?;
            let name = client.store_media(&png, "png")?;
            values["picture"] = render::anki::picture(&name).into();
            uploaded = true;
        }
    }
    if mapped("word_audio") {
        values["word_audio"] = "".into();
        if let Some(recording) = job
            .recording
            .filter(|r| note.matches_recording(&r.term, &r.reading))
        {
            let clip = &recording.clip;
            let ext = Path::new(&clip.filename)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if matches!(
                ext.as_str(),
                "mp3" | "ogg" | "oga" | "wav" | "m4a" | "flac" | "opus"
            ) {
                let name = client.store_media(&clip.data, &ext)?;
                values["word_audio"] = format!("[sound:{name}]").into();
                uploaded = true;
            }
        }
    }
    if let Some(query) = recheck.filter(|_| uploaded) {
        let found = client.existing(&query)?;
        if !found.is_empty() {
            return Ok(Outcome::Existing(found));
        }
    }
    let mut fields = BTreeMap::new();
    for (target, source) in &s.fields {
        if !source.is_empty() {
            fields.insert(target, values.get(source).ok_or("Unknown Anki field.")?);
        }
    }
    let params = json!({"note":{"deckName":s.deck,"modelName":s.model,"fields":fields,"tags":s.tags,"options":options}});
    let id = client
        .call("addNote", params)?
        .as_u64()
        .filter(|id| *id > 0)
        .ok_or("Anki did not confirm the save. Check Anki before retrying.")?;
    Ok(Outcome::Saved(id))
}

type Task = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub struct Queue {
    pages: std::collections::VecDeque<(u64, Arc<Page>)>,
    seq: u64,
    saves: Worker,
    discovery: Worker,
    checks: Worker,
    latest: Arc<std::sync::atomic::AtomicU64>,
}

#[derive(Default)]
struct Worker {
    tx: Option<SyncSender<Task>>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Queue {
    pub fn remember(&mut self, page: Page) -> u64 {
        self.seq += 1;
        self.pages.push_back((self.seq, Arc::new(page)));
        // Selections from one frozen frame share its pixels. Bound distinct frames on high-DPI displays.
        let mut frames = std::collections::HashSet::new();
        let mut bytes = 0;
        let keep = self
            .pages
            .iter()
            .rev()
            .take(16)
            .take_while(|(_, page)| {
                if let Some(frame) = &page.snapshot {
                    if frames.insert(Arc::as_ptr(frame)) {
                        bytes += frame.as_bytes().len();
                    }
                }
                bytes += page.images.values().map(String::len).sum::<usize>();
                bytes <= 128 * 1024 * 1024
            })
            .count()
            .max(1);
        self.pages.drain(..self.pages.len() - keep);
        self.seq
    }
    pub(super) fn owner(&self, token: u64, parent: &str) -> Option<&str> {
        self.pages
            .iter()
            .find(|(id, page)| *id == token && page.parent == parent)
            .map(|(_, page)| page.profile.as_str())
    }
    pub(super) fn enqueue(
        &mut self,
        proxy: &EventLoopProxy<Message>,
        settings: Settings,
        recording: Option<Arc<audio::Recording>>,
        library: &Path,
        preferences: Option<&Value>,
        profile: &str,
        parent: &str,
        token: u64,
        open: Option<Vec<u64>>,
        group: usize,
        selection: String,
        translation: String,
        request: u64,
    ) -> Result<()> {
        let page = self
            .pages
            .iter()
            .find(|(id, page)| {
                *id == token && page.profile == profile && page.parent == parent && settings.enabled
            })
            .ok_or("Reopen the entry to save it.")?
            .1
            .clone();
        let job = Job {
            recording,
            library: library.to_owned(),
            preferences: preferences.cloned(),
            page,
            group,
            selection,
            translation,
            settings,
        };
        self.saves.schedule(proxy, move || {
            let timeout = Duration::from_secs(5);
            let result = if let Some(ids) = open {
                Client::new(&job.settings.endpoint, job.settings.key, timeout)
                    .and_then(|client| client.open_notes(&ids))
                    .map(|_| Outcome::Opened)
            } else {
                send(job, timeout)
            };
            let mut reply = json!({"version":1,"type":"ankiSaved","request":request});
            match result {
                Err(e) => reply["error"] = e.to_string().into(),
                Ok(Outcome::Existing(ids)) => {
                    reply["ids"] = json!(ids);
                    reply["existing"] = true.into();
                }
                Ok(Outcome::Saved(id)) => reply["ids"] = json!([id]),
                Ok(Outcome::Opened) => {}
            }
            reply
        })
    }

    pub(super) fn check(
        &mut self,
        proxy: &EventLoopProxy<Message>,
        token: u64,
        settings: Settings,
    ) -> Result<()> {
        let page = self
            .pages
            .iter()
            .find(|(id, _)| *id == token)
            .ok_or("Entry unavailable.")?
            .1
            .clone();
        let latest = self.latest.clone();
        latest.store(token, Ordering::Release);
        let proxy = proxy.clone();
        self.checks.submit(move || {
            if latest.load(Ordering::Acquire) != token {
                return;
            }
            let words = render::anki::expressions(&page.entries);
            let result = Client::new(&settings.endpoint, settings.key, Duration::from_secs(2))
                .and_then(|client| {
                    client.statuses(
                        &settings.deck,
                        &settings.model,
                        &settings.duplicates,
                        &words,
                    )
                });
            let reply = json!({"version":1,"type":"ankiStatus","token":token,
                               "allow":settings.allow,"groups":result.ok()});
            let _ = proxy.send_event(Message::Result(reply));
        })
    }

    pub fn browse(
        &mut self,
        proxy: &EventLoopProxy<Message>,
        url: String,
        key: Option<String>,
        model: Option<String>,
        request: u64,
    ) -> Result<()> {
        self.discovery.schedule(proxy, move || {
            let mut reply = json!({"version":1,"type":"ankiBrowse","request":request});
            match Client::new(&url, key, Duration::from_secs(5))
                .and_then(|client| client.discover(model.as_deref()))
            {
                Ok(data) => reply["catalog"] = data,
                Err(e) => reply["error"] = e.to_string().into(),
            }
            reply
        })
    }
}
impl Worker {
    fn schedule(
        &mut self,
        proxy: &EventLoopProxy<Message>,
        task: impl FnOnce() -> Value + Send + 'static,
    ) -> Result<()> {
        let proxy = proxy.clone();
        self.submit(move || {
            let _ = proxy.send_event(Message::Result(task()));
        })
    }

    fn submit(&mut self, task: impl FnOnce() + Send + 'static) -> Result<()> {
        let tx = self.tx.get_or_insert_with(|| {
            let (tx, rx) = sync_channel::<Task>(8);
            self.worker = Some(std::thread::spawn(move || {
                for task in rx {
                    task();
                }
            }));
            tx
        });
        tx.try_send(Box::new(task))
            .map_err(|_| "Anki queue full.".into())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    fn sample(url: &str) -> Job {
        let entry = Entry {
            id: "id".into(),
            language: "ja".into(),
            term: "猫".into(),
            reading: "ねこ".into(),
            source: "A".into(),
            definitions: vec![json!("cat")],
            rules: vec![],
            route: String::new(),
            frequencies: vec![],
            inflection: vec![],
            pitches: vec![],
            morphology: vec![],
            lookup_length: 1,
        };
        Job{recording:None,library:PathBuf::new(),preferences:None,page:Arc::new(Page{images:Default::default(),snapshot:None,kanji:vec![],entries:vec![entry],sentence:"猫だ".into(),form:"猫".into(),profile:"ja".into(),parent:"ja".into()}),group:0,selection:"cat & dog".into(),translation:String::new(),
 settings:serde_json::from_value(json!({"endpoint":url,"key":"fixture","deck":"Original","enabled":true,"model":"Basic","fields":{"Front":"expression","Back":"popup-selection-text"},"tags":["wordcel"]})).unwrap()}
    }

    #[test]
    fn credentials_are_scoped_to_the_local_endpoint() -> Result<()> {
        let settings = sample("http://localhost").settings;
        assert!(settings.public().get("key").is_none());
        assert_eq!(settings.public()["hasKey"], true);
        assert_eq!(
            settings.connection("http://127.0.0.1:8765/", None)?.1,
            settings.key
        );
        assert_eq!(
            settings
                .connection("http://localhost", Some(String::new()))?
                .1,
            None
        );
        assert_eq!(settings.connection("http://localhost:9000", None)?.1, None);
        assert_eq!(endpoint("http://[::1]")?, "http://[::1]:8765/");
        for bad in [
            "http://localhost/api",
            "https://localhost",
            "http://example.org",
            "http://localhost:9000?key=1",
            "http://user@localhost",
        ] {
            assert!(endpoint(bad).is_err());
        }
        Ok(())
    }

    #[test]
    fn localhost_save_duplicate_and_retry() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/", listener.local_addr()?);
        let server = std::thread::spawn(move || {
            for response in [
                json!({"result":[{"result":{"Basic":1}},{"result":{"Original":2}}],"error":null}),
                json!({"result":[{"result":[42,42]},{"result":[]}],"error":null}),
                json!({"result":[{"result":["Front","Back"]},{"result":{"Basic":1}},{"result":{"Original":2}}],"error":null}),
                json!({"result":[{"result":[]}],"error":null}),
                json!({"result":null,"error":"duplicate"}),
                json!({"result":[{"result":["Front","Back"]},{"result":{"Basic":1}},{"result":{"Original":2}}],"error":null}),
                json!({"result":[{"result":[]}],"error":null}),
                json!({"result":123,"error":null}),
                json!({"result":[{"result":["Front","Back"]},{"result":{"Basic":1}},{"result":{"Original":2}}],"error":null}),
                json!({"result":[{"result":[]}],"error":null}),
                Value::Null,
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                let mut input = BufReader::new(&socket);
                let mut len = 0;
                loop {
                    let mut line = String::new();
                    assert!(input.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(size) = line.to_lowercase().strip_prefix("content-length:") {
                        len = size.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                input.read_exact(&mut body).unwrap();
                let req: Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(req["version"], 6);
                assert_eq!(req["key"], "fixture");
                if response["result"].is_array() {
                    assert_eq!(req["action"], "multi");
                    for action in req["params"]["actions"].as_array().unwrap() {
                        assert_eq!(action["key"], "fixture");
                    }
                } else {
                    assert_eq!(req["action"], "addNote");
                    let note = &req["params"]["note"];
                    assert_eq!(note["deckName"], "Original");
                    assert_eq!(note["fields"], json!({"Front":"猫","Back":"cat &amp; dog"}));
                    assert_eq!(note["options"]["allowDuplicate"], false);
                }
                if response.is_null() {
                    break;
                }
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",response.to_string().len(),response).unwrap();
            }
        });
        let timeout = Duration::from_secs(2);
        let client = Client::new(&url, Some("fixture".into()), timeout)?;
        assert_eq!(
            client.statuses(
                "Original",
                "Basic",
                &Default::default(),
                &["猫".into(), "犬".into()]
            )?,
            vec![vec![42], vec![]]
        );
        let mut worker = Worker::default();
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..3 {
            let job = sample(&url);
            let tx = tx.clone();
            worker.submit(move || {
                tx.send(send(job, timeout).map_err(|e| e.to_string()))
                    .unwrap();
            })?;
        }
        // Closing the window must drain queued writes, including an unconfirmed final response.
        drop(worker);
        assert_eq!(rx.recv()?.unwrap_err(), "duplicate");
        assert!(matches!(rx.recv()?, Ok(Outcome::Saved(123))));
        assert!(rx
            .recv()?
            .unwrap_err()
            .contains("Check Anki before retrying"));
        server.join().unwrap();
        assert!(send(sample(&url), timeout).is_err());
        Ok(())
    }
    #[test]
    fn timeout_does_not_confirm_save() -> Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/", listener.local_addr()?);
        assert!(send(sample(&url), Duration::from_millis(100)).is_err());
        Ok(())
    }
}
