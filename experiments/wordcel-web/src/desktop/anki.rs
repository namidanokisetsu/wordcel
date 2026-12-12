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
}

fn endpoint(value: &str) -> Result<String> {
    let value = if value.is_empty() {
        "http://127.0.0.1:8765"
    } else {
        value
    };
    let (socket, _) = wordcel_web::loopback::address(value, 8765)
        .filter(|(_, uri)| uri.path() == "/")
        .ok_or("Use a local AnkiConnect address.")?;
    Ok(format!("http://{socket}/"))
}

impl Settings {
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
    pub sentence: String,
    pub form: String,
    pub profile: String,
}

struct Job {
    page: Arc<Page>,
    group: usize,
    selection: String,
    translation: String,
    settings: Settings,
    request: u64,
}

struct Client {
    agent: ureq::Agent,
    url: String,
    key: Option<String>,
}

impl Client {
    fn new(url: &str, key: Option<String>, timeout: Duration) -> Result<Self> {
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(timeout))
            .build()
            .into();
        Ok(Self {
            agent,
            url: endpoint(url)?,
            key,
        })
    }
    fn call(&self, action: &str, params: Value) -> Result<Value> {
        let mut body = json!({"action":action,"version":6,"params":params});
        if let Some(key) = &self.key {
            body["key"] = key.as_str().into();
        }
        let mut response = self
            .agent
            .post(&self.url)
            .send_json(&body)
            .map_err(|_| "Could not reach AnkiConnect.")?;
        let mut data: Value = response
            .body_mut()
            .read_json()
            .map_err(|_| "Invalid Anki response.")?;
        if let Some(error) = data["error"].as_str() {
            return Err(error.to_string().into());
        }
        if data.get("error") != Some(&Value::Null) {
            return Err("Invalid Anki response.".into());
        }
        Ok(data["result"].take())
    }

    fn names(&self, action: &str, params: Value) -> Result<Vec<String>> {
        serde_json::from_value(self.call(action, params)?).map_err(|_| "Invalid Anki list.".into())
    }
}

fn send(job: Job, timeout: Duration) -> Result<()> {
    let s = job.settings;
    let client = Client::new(&s.endpoint, s.key, timeout)?;
    let names = client.names("modelFieldNames", json!({"modelName":s.model}))?;
    if names
        .first()
        .and_then(|f| s.fields.get(f))
        .map(String::as_str)
        != Some("expression")
        || !s.fields.keys().all(|f| names.contains(f))
    {
        return Err("Check Anki fields. Map the first field to Word.".into());
    }
    let page = job.page;
    let values = render::anki::values(
        &page.entries,
        job.group,
        &page.sentence,
        &page.form,
        &job.selection,
        &job.translation,
    )
    .ok_or("Entry unavailable.")?;
    let mut fields = json!({});
    for (target, source) in s.fields {
        fields[target] = values.get(&source).ok_or("Unknown Anki field.")?.clone();
    }
    let note = json!({"deckName":s.deck,"modelName":s.model,"fields":fields,"tags":s.tags,
 "options":{"allowDuplicate":s.allow,"duplicateScope":"deck","duplicateScopeOptions":{"deckName":s.deck,"checkChildren":false,"checkAllModels":false}}});
    if client
        .call("addNote", json!({"note":note}))?
        .as_u64()
        .unwrap_or_default()
        == 0
    {
        return Err("Anki did not confirm the save.".into());
    }
    Ok(())
}

#[derive(Default)]
pub struct Queue {
    pages: std::collections::VecDeque<(u64, Arc<Page>)>,
    seq: u64,
    tx: Option<SyncSender<Job>>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Queue {
    pub fn remember(&mut self, page: Page) -> u64 {
        self.seq += 1;
        self.pages.push_back((self.seq, Arc::new(page)));
        if self.pages.len() > 16 {
            self.pages.pop_front();
        }
        self.seq
    }
    pub fn enqueue(
        &mut self,
        proxy: &EventLoopProxy<Message>,
        settings: Settings,
        profile: &str,
        token: u64,
        group: usize,
        selection: String,
        translation: String,
        request: u64,
    ) -> Result<()> {
        let page = self
            .pages
            .iter()
            .find(|(id, page)| *id == token && page.profile == profile && settings.enabled)
            .ok_or("Reopen the entry to save it.")?
            .1
            .clone();
        let tx = self.tx.get_or_insert_with(|| {
            let (tx, rx) = sync_channel::<Job>(8);
            let proxy = proxy.clone();
            self.worker = Some(std::thread::spawn(move || {
                for job in rx {
                    let request = job.request;
                    let error = send(job, Duration::from_secs(5))
                        .err()
                        .map(|e| e.to_string());
                    let _ = proxy.send_event(Message::Result(
                        json!({"version":1,"type":"ankiSaved","request":request,"error":error}),
                    ));
                }
            }));
            tx
        });
        tx.try_send(Job {
            page,
            group,
            selection,
            translation,
            settings,
            request,
        })
        .map_err(|_| "Anki queue full.".into())
    }
}
impl Drop for Queue {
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
        Job{page:Arc::new(Page{entries:vec![entry],sentence:"猫だ".into(),form:"猫".into(),profile:"ja".into()}),group:0,selection:"cat & dog".into(),translation:String::new(),request:1,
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
                json!({"result":["Front","Back"],"error":null}),
                json!({"result":null,"error":"duplicate"}),
                json!({"result":["Front","Back"],"error":null}),
                json!({"result":123,"error":null}),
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
                    assert_eq!(req["action"], "modelFieldNames");
                } else {
                    assert_eq!(req["action"], "addNote");
                    let note = &req["params"]["note"];
                    assert_eq!(note["deckName"], "Original");
                    assert_eq!(note["fields"], json!({"Front":"猫","Back":"cat &amp; dog"}));
                    assert_eq!(note["options"]["allowDuplicate"], false);
                }
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",response.to_string().len(),response).unwrap();
            }
        });
        let job = sample(&url);
        let mut next = job.settings.clone();
        next.deck = "Changed".into();
        assert_ne!(next.deck, job.settings.deck);
        let timeout = Duration::from_secs(2);
        assert_eq!(send(job, timeout).unwrap_err().to_string(), "duplicate");
        send(sample(&url), timeout)?;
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
