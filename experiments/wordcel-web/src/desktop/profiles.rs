use super::*;
use wordcel_web::search::{DEFAULT_SUGGESTION_LIMIT, MAX_SUGGESTION_LIMIT};

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct LookupPrefs {
    pub selection: bool,
    pub paddle: bool,
    pub refresh: Option<bool>,
    pub suggestion_limit: Option<usize>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct DisplayPrefs {
    pub(super) appearance: Appearance,
    pub snap_scrolling: bool,
    pub dictionary_tabs: bool,
    pub show_parts_of_speech: bool,
    pub preview_senses: u16,
    pub close_on_cursor_leave: bool,
    pub cursor_close_margin: u16,
}
impl Default for DisplayPrefs {
    fn default() -> Self {
        Self {
            appearance: Default::default(),
            snap_scrolling: true,
            dictionary_tabs: false,
            show_parts_of_speech: false,
            preview_senses: 3,
            close_on_cursor_leave: false,
            cursor_close_margin: 60,
        }
    }
}
#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Appearance {
    pub(super) theme: String,
    pub(super) scale: u16,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: "Dark".into(),
            scale: 100,
        }
    }
}
const SEARCH_SHORTCUT: &str = if cfg!(target_os = "macos") {
    "Meta+Shift+KeyD"
} else {
    "Control+Shift+KeyD"
};

fn shortcut_defaults() -> Value {
    let primary = if cfg!(target_os = "macos") {
        "Meta"
    } else {
        "Control"
    };
    let mut defaults = json!({"replay":"KeyR","back":"Alt+ArrowLeft","search":SEARCH_SHORTCUT,
        "next":format!("{primary}+Alt+PageDown"),"previous":format!("{primary}+Alt+PageUp")});
    for (name, key) in [
        ("grab", "X"),
        ("hover", "H"),
        ("copyHover", "Y"),
        ("scan", "S"),
    ] {
        defaults[name] = format!("{primary}+Shift+Key{key}").into();
    }
    defaults
}

fn effective_shortcuts(settings: &Value, id: &str) -> Value {
    let mut bindings = settings["shortcuts"][id]
        .as_object()
        .cloned()
        .unwrap_or_default();
    #[cfg(any(windows, target_os = "macos"))]
    bindings.retain(|name, _| crate::shortcuts::supported(name));
    if !bindings.contains_key("search") {
        #[cfg(any(windows, target_os = "macos"))]
        let taken = crate::shortcuts::uses_chord(
            bindings.values().filter_map(Value::as_str),
            SEARCH_SHORTCUT,
        );
        #[cfg(not(any(windows, target_os = "macos")))]
        let taken = false;
        bindings.insert(
            "search".into(),
            json!(if taken { "" } else { SEARCH_SHORTCUT }),
        );
    }
    bindings
        .entry("back")
        .or_insert_with(|| json!("Alt+ArrowLeft"));
    Value::Object(bindings)
}

fn reset(settings: &mut Value, id: &str, scope: &str) -> Result<()> {
    fn scoped<'a>(
        settings: &'a mut Value,
        key: &str,
        id: &str,
    ) -> Option<&'a mut serde_json::Map<String, Value>> {
        settings.get_mut(key)?.get_mut(id)?.as_object_mut()
    }
    let applies = |page: &str| scope == "profile" || scope == page;
    if !matches!(
        scope,
        "profile" | "popup" | "shortcuts" | "dictionaries" | "audio"
    ) {
        return Err("Unknown reset scope.".into());
    }
    if applies("popup") {
        if let Some(profile) = scoped(settings, "profiles", id) {
            profile.remove("display");
        }
    }
    if scope == "profile" {
        if let Some(profile) = scoped(settings, "profiles", id) {
            profile.remove("suggestionLimit");
        }
    }
    if applies("dictionaries") {
        if let Some(map) = settings
            .get_mut("dictionaries")
            .and_then(Value::as_object_mut)
        {
            map.remove(id);
        }
    }
    if applies("audio") {
        if let Some(audio) = scoped(settings, "audio", id) {
            audio.remove("preferred");
            audio.remove("playback");
        }
    }
    if applies("shortcuts") {
        let preset = shortcut_defaults();
        if let Some(bindings) = scoped(settings, "shortcuts", id) {
            for (name, value) in bindings {
                if value.as_str().is_some_and(|s| !s.is_empty()) && preset.get(name).is_some() {
                    *value = preset[name].clone();
                }
            }
        }
        if let Some(keys) = scoped(settings, "scanKeys", id) {
            let hold = keys.get("hold").and_then(Value::as_str).unwrap_or_default();
            let mouse = |s: &str| matches!(s, "Middle" | "Mouse4" | "Mouse5");
            let mut defaults = Vec::new();
            if hold.split(',').any(|s| !s.is_empty() && !mouse(s)) {
                defaults.push("Shift");
            }
            if hold.split(',').any(mouse) {
                defaults.push("Middle");
            }
            if !defaults.is_empty() {
                *keys = json!({"hold":defaults.join(","),"pin":"Click","dismiss":"Escape",
                    "manual_only":keys.get("manual_only")==Some(&Value::Bool(true)),
                    "auto_copy":keys.get("auto_copy")==Some(&Value::Bool(true)),
                    "refresh":keys.get("refresh")!=Some(&Value::Bool(false))})
                .as_object()
                .unwrap()
                .clone();
            }
        }
    }
    Ok(())
}

impl Desktop {
    pub(super) fn shortcut_bindings(&self) -> Value {
        effective_shortcuts(&self.settings, &self.active)
    }

    pub(super) fn display_prefs(&self, id: &str) -> DisplayPrefs {
        serde_json::from_value(self.settings["profiles"][id]["display"].clone()).unwrap_or_default()
    }
    pub(super) fn language<'a>(&'a self, id: &'a str) -> &'a str {
        profile_language(&self.settings, id)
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
    fn paddle(&self, id: &str) -> bool {
        self.language(id) == "tr"
            && self.settings["profiles"][id]["paddle"]
                .as_bool()
                .unwrap_or(self.paddle_installed)
    }
    pub(super) fn suggestion_limit(&self, id: &str) -> usize {
        self.settings["profiles"][id]["suggestionLimit"]
            .as_u64()
            .map(|limit| limit.min(MAX_SUGGESTION_LIMIT as u64) as usize)
            .unwrap_or(DEFAULT_SUGGESTION_LIMIT)
    }
    #[cfg(any(windows, target_os = "macos"))]
    pub(super) fn provider(&self, id: &str) -> crate::scan::Provider {
        crate::scan::Provider {
            language: self.language(id).into(),
            paddle: self.paddle(id),
        }
    }
    pub(super) fn descriptions(&self) -> Value {
        let mut out = json!({});
        for id in &self.profiles {
            out[id] = json!({"display":self.display_prefs(id),"styles":self.popup_styles(id),"language":self.language(id),"target":self.partner(id),"name":self.settings["profiles"][id]["name"],"paddle":self.paddle(id),"paddleInstalled":self.paddle_installed,"selection":self.settings["profiles"][id]["selection"]==true,"suggestionLimit":self.suggestion_limit(id)});
        }
        out
    }
    pub(super) fn startup(&mut self, preload: bool) -> Result<()> {
        let mut next = self.settings.clone();
        next["preload"] = json!(preload);
        save(&self.settings_path, &next)?;
        self.settings = next;
        Ok(())
    }
    pub(super) fn change_profile(
        &mut self,
        id: &str,
        op: &str,
        name: &str,
        target: &str,
        source: &str,
        lookup: LookupPrefs,
        display: DisplayPrefs,
    ) -> Result<()> {
        let LookupPrefs {
            selection,
            paddle,
            refresh,
            suggestion_limit,
        } = lookup;
        if op != "select" && id != self.active {
            return Err("Profile changed.".into());
        }
        let index = self.profiles.get_index_of(id).ok_or("Unknown profile.")?;
        let mut order = self.profiles.clone();
        let mut next = self.settings.clone();
        let mut active = id.to_owned();
        let scoped = ["scanKeys", "dictionaries", "shortcuts", "audio"];
        match op {
            "select" => {}
            "popup" => {
                self.write_appearance(id, &display)?;
                next["profiles"][id]["display"] = json!(display);
            }
            "lookup" => {
                let profile = &mut next["profiles"][id];
                profile["selection"] = selection.into();
                profile["paddle"] = (paddle && self.language(id) == "tr").into();
                if self.language(id) == "tr" {
                    if let Some(limit) = suggestion_limit {
                        profile["suggestionLimit"] = json!(limit.min(MAX_SUGGESTION_LIMIT));
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(refresh) = refresh {
                    let keys = &mut next["scanKeys"][id];
                    if keys.is_null() {
                        *keys = json!(crate::scan::live::Keys::default());
                    }
                    keys["refresh"] = refresh.into();
                }
            }
            op if op.starts_with("reset-") => {
                let scope = &op[6..];
                reset(&mut next, id, scope)?;
                if matches!(scope, "popup" | "profile") {
                    self.write_appearance(id, &DisplayPrefs::default())?;
                }
            }
            "delete" => {
                if order.len() == 1 {
                    return Err("Keep at least one profile.".into());
                }
                order.shift_remove(id);
                active = order[index.min(order.len() - 1)].clone();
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
                if op == "save" {
                    next["profiles"][id]["name"] = name.into();
                    next["profiles"][id]["target"] = target.into();
                } else {
                    let n = next["serial"].as_u64().unwrap_or(0) + 1;
                    next["serial"] = n.into();
                    active = format!("profile-{n}");
                    if !order.insert(active.clone()) {
                        return Err("Duplicate profile ID.".into());
                    }
                    if op == "duplicate" {
                        for scope in scoped {
                            if let Some(value) = self.settings[scope].get(id) {
                                next[scope][&active] = value.clone();
                            }
                        }
                    }
                    next["profiles"][&active] = json!({"language":language,"name":name,"target":target,"selection":selection,"paddle":paddle && language=="tr","display":display});
                    if op == "duplicate" && language == "tr" {
                        next["profiles"][&active]["suggestionLimit"] = json!(self.suggestion_limit(id));
                    }
                }
            }
            _ => return Err("Unknown profile action.".into()),
        }
        next.as_object_mut()
            .ok_or("Invalid settings.")?
            .remove("custom");
        next["profileOrder"] = json!(order.iter().collect::<Vec<_>>());
        next["active"] = json!(active);
        let prefs = next["dictionaries"].get(&active);
        let language = profile_language(&next, &active);
        let changed = language != self.language(&self.active)
            || prefs != self.settings["dictionaries"].get(&self.active);
        if language == "tr"
            && self
                .search
                .library
                .packs
                .iter()
                .any(|pack| pack.value("language") == "tr")
        {
            self.search.prepare_turkish()?;
        }
        save(&self.settings_path, &next)?;
        if changed {
            self.search.library.configure_profile(language, prefs);
        }
        self.settings = next;
        self.profiles = order;
        self.active = active;
        Ok(())
    }
}

pub(super) fn profile_language<'a>(settings: &'a Value, id: &'a str) -> &'a str {
    settings["profiles"][id]["language"].as_str().unwrap_or(id)
}

#[test]
fn scoped_defaults_preserve_assignments_and_disabled_inputs() -> Result<()> {
    let mut settings = json!({
        "profiles":{"ja":{"language":"ja","name":"Japanese","selection":true,"target":"tr","display":{"headwordFurigana":true}},
            "tr":{"name":"Turkish","target":"ja"}},
        "shortcuts":{"ja":{"search":"","back":"","grab":"Control+KeyG"}},
        "scanKeys":{"ja":{"hold":"Mouse4","pin":"F9","dismiss":"F10","reserve":true}},
        "audio":{"ja":{"path":"audio.db","names":["A","B","C"],"enabled":["C","A"]}},
        "dictionaries":{"ja":{"disabled":["A"]},"tr":{"disabled":["B"]}},
        "hoverStartup":true});
    let original = settings.clone();
    reset(&mut settings, "ja", "popup")?;
    assert!(settings["profiles"]["ja"].get("display").is_none());
    assert_eq!(settings["dictionaries"], original["dictionaries"]);
    reset(&mut settings, "ja", "profile")?;
    assert_eq!(settings["profiles"]["tr"], original["profiles"]["tr"]);
    assert_eq!(settings["profiles"]["ja"]["target"], "tr");
    assert_eq!(settings["hoverStartup"], true);
    assert_eq!(settings["shortcuts"]["ja"]["back"], "");
    assert_eq!(settings["shortcuts"]["ja"]["search"], "");
    assert_eq!(settings["scanKeys"]["ja"]["hold"], "Middle");
    assert_eq!(settings["audio"]["ja"]["path"], "audio.db");
    assert_eq!(settings["dictionaries"], json!({"tr":{"disabled":["B"]}}));
    let mut empty = json!({});
    reset(&mut empty, "ja", "profile")?;
    assert_eq!(empty, json!({}));
    Ok(())
}

#[test]
fn search_default_respects_saved_and_conflicting_shortcuts() {
    let settings = json!({"shortcuts":{
        "disabled":{"search":""},
        "custom":{"search":"Alt+KeyS"},
        "conflict":{"grab":SEARCH_SHORTCUT}
    }});
    assert_eq!(
        effective_shortcuts(&settings, "new")["search"],
        SEARCH_SHORTCUT
    );
    assert_eq!(effective_shortcuts(&settings, "disabled")["search"], "");
    assert_eq!(
        effective_shortcuts(&settings, "custom")["search"],
        "Alt+KeyS"
    );
    #[cfg(any(windows, target_os = "macos"))]
    assert_eq!(effective_shortcuts(&settings, "conflict")["search"], "");
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn legacy_shortcuts_do_not_block_current_bindings() {
    let settings = json!({"shortcuts":{"tr":{
        "anki":"Alt+KeyA", "history":"Alt+KeyH", "translate":SEARCH_SHORTCUT,
        "hover":"Alt+KeyO"
    }}});
    assert_eq!(effective_shortcuts(&settings, "tr"), json!({
        "search":SEARCH_SHORTCUT, "hover":"Alt+KeyO", "back":"Alt+ArrowLeft"
    }));
}
