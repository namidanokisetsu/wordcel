use super::*;

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct LookupPrefs {
    pub selection: bool,
    pub automatic: bool,
    pub all: bool,
    pub paddle: bool,
    pub refresh: Option<bool>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct DisplayPrefs {
    pub appearance: Appearance,
    pub snap_scrolling: bool,
    pub shown_grammar: Vec<String>,
    pub shown_etymology: Vec<String>,
    pub hidden_examples: Vec<String>,
    pub examples_per_meaning: Option<u8>,
    pub headword_furigana: bool,
    pub definition_furigana: bool,
    pub preview_pitch: bool,
    pub pinned_pitch: bool,
    pub preview_grammar: bool,
    pub pinned_grammar: bool,
    pub preview_inflections: bool,
    pub pinned_inflections: bool,
    pub preview_parts_of_speech: bool,
    pub pinned_parts_of_speech: bool,
    pub pinned_sentence: bool,
    pub sentence_audio_button: bool,
    pub word_audio_button: bool,
    pub anki_button: bool,
    pub translate_button: bool,
    pub copy_button: bool,
    pub close_button: bool,
    pub back_button: bool,
    pub close_on_cursor_leave: bool,
    pub cursor_close_margin: u16,
    pub compact_preview: bool,
    pub preview_definitions: u8,
    pub dictionary_labels: bool,
    pub preview_frequency: bool,
    pub pinned_frequency: bool,
}
impl Default for DisplayPrefs {
    fn default() -> Self {
        Self {
            appearance: Default::default(),
            snap_scrolling: true,
            shown_grammar: vec![],
            shown_etymology: vec![],
            hidden_examples: vec![],
            examples_per_meaning: None,
            headword_furigana: false,
            definition_furigana: true,
            preview_pitch: true,
            pinned_pitch: true,
            preview_grammar: false,
            pinned_grammar: false,
            preview_inflections: false,
            pinned_inflections: false,
            preview_parts_of_speech: true,
            pinned_parts_of_speech: true,
            pinned_sentence: false,
            sentence_audio_button: false,
            word_audio_button: true,
            anki_button: true,
            translate_button: true,
            copy_button: false,
            close_button: true,
            back_button: true,
            close_on_cursor_leave: false,
            cursor_close_margin: 60,
            compact_preview: true,
            preview_definitions: 3,
            dictionary_labels: true,
            preview_frequency: true,
            pinned_frequency: true,
        }
    }
}
#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Appearance {
    theme: String,
    custom: [String; 4],
    font: String,
    body_size: u16,
    heading_size: u16,
    reading_size: u16,
    sentence_size: u16,
    scale: u16,
    ruby: u16,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: "Dark".into(),
            custom: ["#000000", "#ffffff", "#ffffff", "#b8b8b8"].map(str::to_owned),
            font: String::new(),
            body_size: 15,
            heading_size: 20,
            reading_size: 16,
            sentence_size: 15,
            scale: 100,
            ruby: 50,
        }
    }
}
pub(super) fn shortcut_preset() -> Value {
    let primary = if cfg!(target_os = "macos") {
        "Meta"
    } else {
        "Control"
    };
    let mut preset = json!({"anki":"Shift+KeyA","history":"Shift+KeyH","replay":"KeyR","back":"Alt+ArrowLeft",
        "next":format!("{primary}+Alt+PageDown"),"previous":format!("{primary}+Alt+PageUp")});
    for (name, key) in [
        ("search", "D"),
        ("translate", "T"),
        ("grab", "X"),
        ("hover", "H"),
        ("copyHover", "Y"),
        ("scan", "S"),
    ] {
        preset[name] = format!("{primary}+Shift+Key{key}").into();
    }
    preset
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
        "profile" | "popup" | "shortcuts" | "dictionaries" | "anki" | "audio" | "translation"
    ) {
        return Err("Unknown reset scope.".into());
    }
    if applies("popup") {
        if let Some(profile) = scoped(settings, "profiles", id) {
            profile.remove("display");
        }
        if let Some(layout) = scoped(settings, "layouts", id) {
            layout.insert("selected".into(), json!(""));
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
    if applies("anki") {
        if let Some(anki) = scoped(settings, "profiles", id)
            .and_then(|profile| profile.get_mut("anki"))
            .and_then(Value::as_object_mut)
        {
            anki.retain(|name, _| matches!(name.as_str(), "enabled" | "endpoint" | "key"));
        }
    }
    if applies("translation") {
        if let Some(profile) = scoped(settings, "profiles", id) {
            profile.remove("target");
        }
        if let Some(translation) = scoped(settings, "translation", id) {
            translation.remove("chunk_size");
            translation.remove("stream");
            translation.remove("auto_sentences");
            translation.remove("auto_miss");
        }
    }
    if applies("audio") {
        if let Some(audio) = scoped(settings, "audio", id) {
            if let (Some(names), Some(enabled)) = (
                audio.get("names").and_then(Value::as_array),
                audio.get("enabled").and_then(Value::as_array),
            ) {
                let ordered = json!(names
                    .iter()
                    .filter(|n| enabled.contains(n))
                    .collect::<Vec<_>>());
                audio.insert("enabled".into(), ordered);
            }
        }
    }
    if applies("shortcuts") {
        let preset = shortcut_preset();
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
    fn paddle(&self, id: &str) -> bool {
        self.language(id) == "tr"
            && self.settings["profiles"][id]["paddle"]
                .as_bool()
                .unwrap_or(self.paddle_installed)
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
            out[id] = json!({"recommendations":super::catalog::choices(self.language(id)),"display":self.display_prefs(id),"language":self.language(id),"target":self.partner(id),"name":self.settings["profiles"][id]["name"],"paddle":self.paddle(id),"paddleInstalled":self.paddle_installed,"searchAll":self.settings["profiles"][id]["searchAll"]==true,"automaticSelection":self.settings["profiles"][id]["automaticSelection"]==true,"selection":self.settings["profiles"][id]["selection"]==true});
        }
        out
    }
    pub(super) fn startup(&mut self, id: &str, preload: bool) -> Result<()> {
        if !id.is_empty() && !self.profiles.contains(id) {
            return Err("Unknown profile.".into());
        }
        let mut next = self.settings.clone();
        next["startup"] = json!(id);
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
            automatic,
            all,
            paddle,
            refresh,
        } = lookup;
        if op != "select" && id != self.active {
            return Err("Profile changed.".into());
        }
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
            "popup" => next["profiles"][id]["display"] = json!(display),
            "lookup" => {
                let profile = &mut next["profiles"][id];
                profile["selection"] = selection.into();
                profile["automaticSelection"] = automatic.into();
                profile["searchAll"] = all.into();
                profile["paddle"] = (paddle && self.language(id) == "tr").into();
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(refresh) = refresh {
                    let keys = &mut next["scanKeys"][id];
                    if keys.is_null() {
                        *keys = json!(crate::scan::live::Keys::default());
                    }
                    keys["refresh"] = refresh.into();
                }
            }
            op if op.starts_with("reset-") => reset(&mut next, id, &op[6..])?,
            "delete" => {
                if order.len() == 1 {
                    return Err("Keep at least one profile.".into());
                }
                order.shift_remove(id);
                active = order[index.min(order.len() - 1)].clone();
                if next["startup"] == id {
                    next["startup"] = json!(active);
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
                    let anki = if op == "new" {
                        Value::Null
                    } else {
                        self.settings["profiles"][id]["anki"].clone()
                    };
                    next["profiles"][&active] = json!({"anki":anki,"language":language,"name":name,"target":target,"selection":selection,"paddle":paddle && language=="tr","searchAll":all,"automaticSelection":automatic && op!="new","display":display});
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
        let changed = prefs != self.settings["dictionaries"].get(&self.active);
        if (changed || next["profiles"][&active]["searchAll"] == true)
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
            self.search.library.configure(prefs);
        }
        self.settings = next;
        self.profiles = order;
        self.active = active;
        Ok(())
    }
}

#[test]
fn scoped_defaults_preserve_assignments_and_disabled_inputs() -> Result<()> {
    let mut settings = json!({
        "profiles":{"ja":{"language":"ja","name":"Japanese","selection":true,"target":"tr","display":{"headwordFurigana":true},
            "anki":{"enabled":true,"endpoint":"http://127.0.0.1:8765","key":"fixture","deck":"Vocabulary","fields":{"Word":"expression"}}},
            "tr":{"name":"Turkish","target":"ja"}},
        "shortcuts":{"ja":{"search":"","back":"","anki":"KeyS","grab":"Control+KeyG"}},
        "scanKeys":{"ja":{"hold":"Mouse4","pin":"F9","dismiss":"F10","reserve":true}},
        "translation":{"ja":{"enabled":true,"endpoint":"http://127.0.0.1:9999/v1","model":"local","stream":false,"chunk_size":300}},
        "layouts":{"ja":{"selected":"Reading","presets":{"Reading":{}}}},
        "audio":{"ja":{"path":"audio.db","names":["A","B","C"],"enabled":["C","A"]}},
        "dictionaries":{"ja":{"disabled":["A"]},"tr":{"disabled":["B"]}},
        "history":{"enabled":true,"delay":3.0},"hoverStartup":true});
    let original = settings.clone();
    reset(&mut settings, "ja", "popup")?;
    assert!(settings["profiles"]["ja"].get("display").is_none());
    assert_eq!(settings["layouts"]["ja"]["selected"], "");
    assert_eq!(
        settings["layouts"]["ja"]["presets"],
        original["layouts"]["ja"]["presets"]
    );
    assert_eq!(settings["translation"], original["translation"]);
    assert_eq!(
        settings["profiles"]["ja"]["anki"],
        original["profiles"]["ja"]["anki"]
    );
    reset(&mut settings, "ja", "profile")?;
    assert_eq!(
        settings["profiles"]["ja"],
        json!({"language":"ja","name":"Japanese","selection":true,
        "anki":{"enabled":true,"endpoint":"http://127.0.0.1:8765","key":"fixture"}})
    );
    assert_eq!(settings["profiles"]["tr"], original["profiles"]["tr"]);
    assert_eq!(settings["history"], original["history"]);
    assert_eq!(settings["hoverStartup"], true);
    assert_eq!(settings["shortcuts"]["ja"]["back"], "");
    assert_eq!(settings["shortcuts"]["ja"]["search"], "");
    assert_eq!(settings["shortcuts"]["ja"]["anki"], "Shift+KeyA");
    assert_eq!(settings["scanKeys"]["ja"]["hold"], "Middle");
    assert_eq!(settings["audio"]["ja"]["enabled"], json!(["A", "C"]));
    assert_eq!(settings["audio"]["ja"]["path"], "audio.db");
    assert_eq!(settings["dictionaries"], json!({"tr":{"disabled":["B"]}}));
    let translation: wordcel_web::translation::Settings =
        serde_json::from_value(settings["translation"]["ja"].clone())?;
    assert!(translation.enabled && translation.stream);
    assert_eq!(translation.model, "local");
    assert_eq!(translation.chunk_size, 2000);
    assert_eq!(translation.endpoint, "http://127.0.0.1:9999/v1");
    let mut empty = json!({});
    reset(&mut empty, "ja", "profile")?;
    assert_eq!(empty, json!({}));
    Ok(())
}
