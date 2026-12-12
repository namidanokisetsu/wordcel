mod suggest;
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

pub struct Check {
    pub options: Value,
    pub recheck: Option<String>,
    pub existing: Vec<u64>,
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
            key: key.filter(|value| !value.is_empty()),
        })
    }
    fn action(&self, action: &str, params: Value) -> Value {
        let mut body = json!({"action":action,"version":6});
        body["params"] = params;
        if let Some(key) = &self.key {
            body["key"] = key.as_str().into();
        }
        body
    }

    pub fn call(&self, action: &str, params: Value) -> Result<Value> {
        let body = self.action(action, params);
        let failure = if action == "addNote" {
            "Anki did not confirm the save. Check Anki before retrying."
        } else {
            "Could not reach AnkiConnect."
        };
        let invalid = if action == "addNote" {
            failure
        } else {
            "Invalid Anki response."
        };
        let mut response = self
            .agent
            .post(&self.url)
            .send_json(&body)
            .map_err(|_| failure)?;
        if response.status() != 200 {
            return Err(invalid.into());
        }
        let mut data: Value = response.body_mut().read_json().map_err(|_| invalid)?;
        if let Some(error) = data["error"].as_str() {
            return Err(self.service_error(error).into());
        }
        if data.get("error") != Some(&Value::Null) || data.get("result").is_none() {
            return Err(invalid.into());
        }
        Ok(data["result"].take())
    }

    fn service_error(&self, error: &str) -> String {
        if self.key.as_ref().is_some_and(|key| error.contains(key)) {
            return "AnkiConnect rejected the request.".into();
        }
        if let Some(name) = error.strip_prefix("model was not found: ") {
            return format!("Anki note type missing: {name}. Refresh Anki settings.");
        }
        error.to_owned()
    }

    pub fn names(&self, action: &str, params: Value) -> Result<Vec<String>> {
        serde_json::from_value(self.call(action, params)?).map_err(|_| "Invalid Anki list.".into())
    }

    pub fn discover(&self, model: Option<&str>) -> Result<Value> {
        if let Some(model) = model {
            let names = self.names("modelFieldNames", json!({"modelName":model}))?;
            let suggestions: Vec<_> = names.iter().map(|name| suggest::suggest(name)).collect();
            return Ok(json!({"model":model, "fields":names,"suggestions":suggestions}));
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

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scope {
    #[default]
    Deck,
    DeckRoot,
    Decks,
    Collection,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Duplicates {
    scope: Scope,
    decks: Vec<String>,
    all_models: bool,
}

fn positive(v: &Value) -> bool {
    v.as_u64().is_some_and(|id| id > 0)
}
fn ids(value: &Value) -> Result<&serde_json::Map<String, Value>> {
    value
        .as_object()
        .filter(|m| m.values().all(positive))
        .ok_or_else(|| "Invalid Anki catalog.".into())
}

impl Client {
    fn batch(&self, actions: Vec<Value>) -> Result<Vec<Value>> {
        let count = actions.len();
        let data = self.call("multi", json!({"actions":actions}))?;
        let Value::Array(items) = data else {
            return Err("Invalid Anki batch.".into());
        };
        if items.len() != count {
            return Err("Invalid Anki batch size.".into());
        }
        items
            .into_iter()
            .map(|mut item| {
                if let Some(error) = item["error"].as_str() {
                    return Err(self.service_error(error).into());
                }
                if !item["error"].is_null() || item.get("result").is_none() {
                    return Err("Anki check failed.".into());
                }
                Ok(item["result"].take())
            })
            .collect()
    }

    pub fn store_media(&self, data: &[u8], extension: &str) -> Result<String> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use sha2::{Digest, Sha256};
        let digest = format!("{:x}", Sha256::digest(data));
        let filename = format!("wordcel-{}.{extension}", &digest[..24]);
        let result = self.call(
            "storeMediaFile",
            json!({"filename":filename,"data":STANDARD.encode(data)}),
        )?;
        result
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "Anki did not confirm the media upload.".into())
    }

    pub fn check(
        &self,
        deck: &str,
        model: &str,
        fields: &std::collections::BTreeMap<String, String>,
        expression: &str,
        allow: bool,
        duplicates: &Duplicates,
    ) -> Result<Check> {
        let root = deck.split("::").next().unwrap();
        let tree = duplicates.scope == Scope::DeckRoot;
        let collection = duplicates.scope == Scope::Collection;
        let mut options = json!({"allowDuplicate":allow,"duplicateScope":if collection{"collection"}else{"deck"},
            "duplicateScopeOptions":{"checkAllModels":duplicates.all_models}});
        if !collection {
            options["duplicateScopeOptions"]["deckName"] = if tree { root } else { deck }.into();
            options["duplicateScopeOptions"]["checkChildren"] = tree.into();
        }
        let params = json!({"modelName":model});
        let mut meta = if allow {
            vec![self.call("modelFieldNames", params)?]
        } else {
            let mut actions = vec![
                self.action("modelFieldNames", params),
                self.action("modelNamesAndIds", json!({})),
            ];
            if !collection {
                actions.push(self.action("deckNamesAndIds", json!({})))
            }
            self.batch(actions)?
        };
        let names: Vec<String> = serde_json::from_value(meta[0].take())?;
        if names
            .first()
            .and_then(|f| fields.get(f))
            .map(String::as_str)
            != Some("expression")
            || !fields.keys().all(|f| names.contains(f))
        {
            return Err("Check Anki fields. Map the first field to Word.".into());
        }
        if expression.is_empty() {
            return Err("Choose a word to add.".into());
        }
        if allow {
            return Ok(Check {
                options,
                recheck: None,
                existing: vec![],
            });
        }
        let query = Self::queries(
            deck,
            model,
            duplicates,
            &meta[1..],
            &[expression.to_owned()],
        )?
        .remove(0);
        let existing = self.existing(&query)?;
        Ok(Check {
            options,
            recheck: (!collection).then_some(query),
            existing,
        })
    }

    pub fn existing(&self, query: &str) -> Result<Vec<u64>> {
        let results = self.batch(vec![self.action("findNotes", json!({"query":query}))])?;
        Self::note_ids(&results[0])
    }

    pub fn statuses(
        &self,
        deck: &str,
        model: &str,
        duplicates: &Duplicates,
        words: &[String],
    ) -> Result<Vec<Vec<u64>>> {
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let mut actions = vec![self.action("modelNamesAndIds", json!({}))];
        if duplicates.scope != Scope::Collection {
            actions.push(self.action("deckNamesAndIds", json!({})));
        }
        let meta = self.batch(actions)?;
        let queries = Self::queries(deck, model, duplicates, &meta, words)?;
        let actions = queries
            .into_iter()
            .map(|query| self.action("findNotes", json!({"query":query})))
            .collect();
        self.batch(actions)?.iter().map(Self::note_ids).collect()
    }

    fn queries(
        deck: &str,
        model: &str,
        duplicates: &Duplicates,
        meta: &[Value],
        words: &[String],
    ) -> Result<Vec<String>> {
        let collection = duplicates.scope == Scope::Collection;
        let tree = duplicates.scope == Scope::DeckRoot;
        let root = deck.split("::").next().unwrap();
        let models = ids(&meta[0])?;
        if !models.contains_key(model) {
            return Err("Check the Anki note type.".into());
        }
        let mut query = String::new();
        if !collection {
            let decks = ids(&meta[1])?;
            let selected = duplicates.scope == Scope::Decks;
            if !decks.contains_key(deck)
                || (selected && duplicates.decks.iter().any(|d| !decks.contains_key(d)))
            {
                return Err("Refresh Anki decks.".into());
            }
            let matches = decks
                .iter()
                .filter(|(name, _)| {
                    *name == deck
                        || (selected && duplicates.decks.contains(name))
                        || (tree && name.split("::").next() == Some(root))
                })
                .map(|(_, id)| id.to_string())
                .collect::<Vec<_>>();
            query = format!("did:{} ", matches.join(","));
        }
        Ok(words
            .iter()
            .map(|expression| {
                let mut query = query.clone();
                // The rendered expression already has Anki's HTML escaping.
                let text = expression.replace('\\', "\\\\").replace('"', "\\\"");
                let terms = models
                    .iter()
                    .filter(|(name, _)| duplicates.all_models || *name == model)
                    .map(|(_, id)| format!("\"dupe:{id},{text}\""))
                    .collect::<Vec<_>>();
                query.push_str(&format!("({})", terms.join(" or ")));
                query
            })
            .collect())
    }

    fn note_ids(value: &Value) -> Result<Vec<u64>> {
        let found = value
            .as_array()
            .filter(|items| items.iter().all(positive))
            .ok_or("Invalid Anki note IDs.")?;
        Ok(found
            .iter()
            .filter_map(Value::as_u64)
            .collect::<indexmap::IndexSet<_>>()
            .into_iter()
            .collect())
    }

    pub fn open_notes(&self, notes: &[u64]) -> Result<()> {
        if notes.is_empty() || notes.contains(&0) {
            return Err("Invalid Anki note IDs.".into());
        }
        let ids = notes
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        self.call("guiBrowse", json!({"query":format!("nid:{ids}")}))?;
        Ok(())
    }
}

#[test]
fn empty_imported_key_preserves_service_errors() {
    let client = Client::new("", Some(String::new()), Duration::from_secs(3)).unwrap();
    assert!(client.action("version", json!({})).get("key").is_none());
    let error = "model was not found: Old model";
    assert!(client.service_error(error).contains("Old model"));
    assert_eq!(client.service_error("duplicate"), "duplicate");
    let keyed = Client::new("", Some("secret".into()), Duration::from_secs(3)).unwrap();
    assert!(!keyed.service_error("bad key secret").contains("secret"));
}
