use crate::Result;
use serde_json::{json, Value};
use std::time::Duration;

pub fn endpoint(value: &str) -> Result<String> {
    let value = if value.is_empty() {
        "http://127.0.0.1:8765"
    } else {
        value
    };
    let (socket, _) = crate::loopback::address(value, 8765)
        .filter(|(_, uri)| uri.path() == "/")
        .ok_or("Use a local AnkiConnect address.")?;
    Ok(format!("http://{socket}/"))
}

pub struct Client {
    agent: ureq::Agent,
    url: String,
    key: Option<String>,
}

impl Client {
    pub fn new(url: &str, key: Option<String>, timeout: Duration) -> Result<Self> {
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
    pub fn call(&self, action: &str, params: Value) -> Result<Value> {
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
            if self.key.as_ref().is_some_and(|key| error.contains(key)) {
                return Err("AnkiConnect rejected the request.".into());
            }
            return Err(error.to_string().into());
        }
        if data.get("error") != Some(&Value::Null) {
            return Err("Invalid Anki response.".into());
        }
        Ok(data["result"].take())
    }

    pub fn names(&self, action: &str, params: Value) -> Result<Vec<String>> {
        serde_json::from_value(self.call(action, params)?).map_err(|_| "Invalid Anki list.".into())
    }

    pub fn discover(&self, model: Option<&str>) -> Result<Value> {
        if let Some(model) = model {
            let names = self.names("modelFieldNames", json!({"modelName":model}))?;
            return Ok(json!({"model":model, "fields":names}));
        }
        if self
            .call("version", json!({}))?
            .as_u64()
            .unwrap_or_default()
            < 6
        {
            return Err("Update AnkiConnect to version 6.".into());
        }
        let decks = self.names("deckNames", json!({}))?;
        let models = self.names("modelNames", json!({}))?;
        Ok(json!({"decks":decks, "models":models}))
    }
}
