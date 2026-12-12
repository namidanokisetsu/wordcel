use super::*;

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct DisplayPrefs {
    pub headword_furigana: bool,
    pub definition_furigana: bool,
    pub preview_pitch: bool,
    pub pinned_pitch: bool,
    pub preview_frequency: bool,
    pub pinned_frequency: bool,
}
impl Default for DisplayPrefs {
    fn default() -> Self {
        Self {
            headword_furigana: false,
            definition_furigana: true,
            preview_pitch: true,
            pinned_pitch: true,
            preview_frequency: true,
            pinned_frequency: true,
        }
    }
}
impl Desktop {
    pub(super) fn display_prefs(&self, id: &str) -> DisplayPrefs {
        serde_json::from_value(self.settings["profiles"][id]["display"].clone()).unwrap_or_default()
    }
    pub(super) fn language<'a>(&'a self, id: &'a str) -> &'a str {
        self.settings["profiles"][id]["language"]
            .as_str()
            .unwrap_or(id)
    }
    pub(super) fn partner<'a>(&'a self, id: &str) -> &'a str {
        self.settings["profiles"][id]["target"]
            .as_str()
            .unwrap_or(if self.language(id) == "en" {
                "ja"
            } else {
                "en"
            })
    }
    pub(super) fn descriptions(&self) -> Value {
        let mut out = json!({});
        for id in &self.profiles {
            out[id] = json!({"display":self.display_prefs(id),"language":self.language(id),"target":self.partner(id),"name":self.settings["profiles"][id]["name"],"selection":self.settings["profiles"][id]["selection"]==true});
        }
        out
    }
    pub(super) fn startup(&mut self, id: &str) -> Result<()> {
        if !id.is_empty() && !self.profiles.contains(id) {
            return Err("Unknown profile.".into());
        }
        let mut next = self.settings.clone();
        next["startup"] = json!(id);
        save(&self.settings_path, &next)?;
        self.settings = next;
        Ok(())
    }
    pub(super) fn change_profile(
        &mut self,
        root: &Path,
        id: &str,
        op: &str,
        name: &str,
        target: &str,
        source: &str,
        selection: bool,
        display: DisplayPrefs,
    ) -> Result<()> {
        let index = self.profiles.get_index_of(id).ok_or("Unknown profile.")?;
        let mut order = self.profiles.clone();
        let mut next = self.settings.clone();
        let mut active = id.to_owned();
        let scoped = [
            "layouts",
            "scanKeys",
            "dictionaries",
            "shortcuts",
            "translation",
            "audio",
        ];
        match op {
            "select" => {}
            "delete" => {
                if order.len() == 1 {
                    return Err("Keep at least one profile.".into());
                }
                order.shift_remove(id);
                active = order[index.min(order.len() - 1)].clone();
                if next["startup"] == id {
                    next["startup"] = json!(active);
                }
                if let Some(custom) = next["custom"].as_array_mut() {
                    custom.retain(|v| v != id)
                }
                if !id.starts_with("profile-") {
                    next["deleted"][id] = true.into()
                }
                for scope in scoped.into_iter().chain(["profiles"]) {
                    if let Some(map) = next[scope].as_object_mut() {
                        map.remove(id);
                    }
                }
            }
            "save" | "duplicate" | "new" => {
                let name = name.trim();
                if name.is_empty() {
                    return Err("Name the profile.".into());
                }
                let language = if op == "new" {
                    if source.is_empty()
                        || !source
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    {
                        return Err("Choose a language.".into());
                    }
                    source
                } else {
                    self.language(id)
                };
                if target == language
                    || target.is_empty()
                    || !target
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                {
                    return Err("Choose another target.".into());
                }
                if op != "save" {
                    let n = next["serial"].as_u64().unwrap_or(0) + 1;
                    next["serial"] = n.into();
                    active = format!("profile-{n}");
                    if !order.insert(active.clone()) {
                        return Err("Duplicate profile ID.".into());
                    }
                    if next["custom"].is_null() {
                        next["custom"] = json!([]);
                    }
                    next["custom"]
                        .as_array_mut()
                        .ok_or("Invalid profiles.")?
                        .push(json!(active));
                    if op == "duplicate" {
                        for scope in scoped {
                            if let Some(value) = self.settings[scope].get(id) {
                                next[scope][&active] = value.clone();
                            }
                        }
                    }
                }
                let anki = if op == "new" {
                    Value::Null
                } else {
                    self.settings["profiles"][id]["anki"].clone()
                };
                next["profiles"][&active] = json!({"anki":anki,"language":language,"name":name,"target":target,"selection":selection,"display":display});
            }
            _ => return Err("Unknown profile action.".into()),
        }
        next["active"] = json!(active);
        let prefs = next["dictionaries"].get(&active);
        let replacement = if prefs != self.settings["dictionaries"].get(&self.active) {
            let library = Library::open(root, prefs)?;
            if !library.active("tr", None).is_empty() {
                self.search.prepare_turkish()?;
            }
            Some(library)
        } else {
            None
        };
        save(&self.settings_path, &next)?;
        if let Some(library) = replacement {
            self.search.library = library;
        }
        self.settings = next;
        self.profiles = order;
        self.active = active;
        Ok(())
    }
}
