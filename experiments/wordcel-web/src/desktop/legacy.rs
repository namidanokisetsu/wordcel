use super::*;
mod ini;
use ini::Ini;

fn chord(binding: &str) -> Option<String> {
    if binding.is_empty() {
        return Some(String::new());
    }
    let mut modifiers = [false; 4];
    let mut key = None;
    for part in binding.split('+') {
        let value = part.trim().trim_matches(['<', '>']).to_ascii_lowercase();
        let name = match value.as_str() {
            "ctrl" | "control" => {
                modifiers[0] = true;
                continue;
            }
            "shift" => {
                modifiers[1] = true;
                continue;
            }
            "alt" | "option" => {
                modifiers[2] = true;
                continue;
            }
            "cmd" | "command" | "meta" => {
                modifiers[3] = true;
                continue;
            }
            "left" | "right" | "up" | "down" => {
                format!("Arrow{}{}", value[..1].to_uppercase(), &value[1..])
            }
            "pgup" | "page_up" => "PageUp".into(),
            "pgdown" | "pgdn" | "page_down" => "PageDown".into(),
            "space" => "Space".into(),
            _ if value.len() == 1 && value.as_bytes()[0].is_ascii_alphabetic() => {
                format!("Key{}", value.to_ascii_uppercase())
            }
            _ if value.len() == 1 && value.as_bytes()[0].is_ascii_digit() => {
                format!("Digit{value}")
            }
            _ if value
                .strip_prefix('f')
                .and_then(|v| v.parse::<u8>().ok())
                .is_some_and(|n| (1..=12).contains(&n)) =>
            {
                value.to_ascii_uppercase()
            }
            _ => return None,
        };
        if key.replace(name).is_some() {
            return None;
        }
    }
    let mut parts: Vec<_> = ["Control", "Shift", "Alt", "Meta"]
        .into_iter()
        .zip(modifiers)
        .filter_map(|(name, on)| on.then_some(name))
        .collect();
    parts.push(key.as_deref()?);
    Some(parts.join("+"))
}

fn activation(value: &str) -> Option<String> {
    let mut groups = IndexSet::new();
    for group in value.split(',') {
        let mut keys = IndexSet::new();
        for part in group.split('+').map(str::trim).filter(|k| !k.is_empty()) {
            keys.insert(match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => "Control",
                "shift" => "Shift",
                "alt" | "option" => "Alt",
                "cmd" | "command" | "meta" => "Meta",
                "middle" | "button2" => "Middle",
                "mouse4" | "x1" => "Mouse4",
                "mouse5" | "x2" => "Mouse5",
                _ => return None,
            });
        }
        if keys.len() > 1
            && keys
                .iter()
                .any(|k| matches!(*k, "Middle" | "Mouse4" | "Mouse5"))
        {
            return None;
        }
        if !keys.is_empty() {
            groups.insert(keys.into_iter().collect::<Vec<_>>().join("+"));
        }
    }
    (!groups.is_empty()).then(|| groups.into_iter().collect::<Vec<_>>().join(","))
}

const LABELS: [(&str, &str); 14] = [
    ("close_on_cursor_leave", "closeOnCursorLeave"),
    ("buttons/audio_sentence", "sentenceAudioButton"),
    ("buttons/audio", "wordAudioButton"),
    ("buttons/anki", "ankiButton"),
    ("buttons/translate", "translateButton"),
    ("buttons/copy", "copyButton"),
    ("buttons/close", "closeButton"),
    ("buttons/back", "backButton"),
    ("compact_preview", "compactPreview"),
    ("dictionary_labels", "dictionaryLabels"),
    ("preview_grammar", "previewGrammar"),
    ("pinned_grammar", "pinnedGrammar"),
    ("preview_parts_of_speech", "previewPartsOfSpeech"),
    ("pinned_parts_of_speech", "pinnedPartsOfSpeech"),
];

// Earlier developer imports omitted these controls. Fill only missing choices on matching profiles.
#[cfg(windows)]
pub(super) fn restore_labels(settings: &mut Value) {
    let Some(profiles) = settings["profiles"].as_object_mut() else {
        return;
    };
    for (id, profile) in profiles {
        let Some(display) = profile["display"].as_object_mut() else {
            continue;
        };
        if !id
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'-' | b'_'))
            || display.contains_key("previewDefinitions")
                && LABELS.iter().all(|(_, name)| display.contains_key(*name))
        {
            continue;
        }
        let Ok(key) =
            windows_registry::CURRENT_USER.open(format!(r"Software\wordcel\wordcel\profiles\{id}"))
        else {
            continue;
        };
        if let Ok(margin) = key.get_u32("cursor_close_margin") {
            display
                .entry("cursorCloseMargin")
                .or_insert(json!(margin.min(300)));
        }
        if let Ok(limit) = key.get_u32("preview_definitions") {
            display
                .entry("previewDefinitions")
                .or_insert(json!(limit.min(50)));
        }
        let buttons = key.open("buttons").ok();
        for (old, new) in LABELS {
            let value = match old.strip_prefix("buttons/") {
                Some(name) => buttons.as_ref().and_then(|b| b.get_string(name).ok()),
                None => key.get_string(old).ok(),
            };
            if let Some(value) = value {
                display
                    .entry(new)
                    .or_insert(json!(matches!(value.as_str(), "true" | "1")));
            }
        }
    }
}

fn convert(ini: &Ini) -> Result<Value> {
    let mut order: IndexSet<String> = ini.list("profile_order")?.into_iter().collect();
    let ids: IndexSet<_> = ini.profiles().collect();
    order.retain(|id| ids.contains(id.as_str()));
    order.extend(ids.iter().map(|id| id.to_string()));
    let mut out = json!({});
    if let Some(size) = ini.get("corner_size") {
        if let Some((w, h)) = size
            .strip_prefix("@Size(")
            .and_then(|s| s.strip_suffix(')'))
            .and_then(|s| s.split_once(' '))
        {
            if let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) {
                out["cornerSize"] = json!([w, h]);
            }
        }
    }
    let removed = ini.list("removed_profiles")?;
    for id in &removed {
        if !order.contains(id) {
            out["deleted"][id] = true.into();
        }
    }
    let active = ini
        .get("profile")
        .filter(|id| !id.is_empty() && !removed.contains(id));
    if let Some(id) = &active {
        order.insert(id.clone());
    }
    if order.is_empty() {
        return Err("No Wordcel profiles in this settings backup.".into());
    }
    out["active"] = json!(active.as_ref().unwrap_or(&order[0]));
    if let Some(startup) = ini.get("initial_profile").filter(|id| order.contains(id)) {
        out["startup"] = json!(startup);
    }
    out["preload"] = json!(!matches!(
        ini.get("ocr/preload").as_deref(),
        Some("false" | "0")
    ));
    out["profileOrder"] = json!(order.iter().collect::<Vec<_>>());
    for id in order {
        let prefix = format!("profiles/{id}/");
        let get = |key: &str| ini.get(&format!("{prefix}{key}"));
        let enabled = |key: &str| matches!(get(key).as_deref(), Some("true" | "1"));
        let list = |key: &str| ini.list(&format!("{prefix}{key}"));
        let language = get("language").unwrap_or_else(|| id.clone());
        if ![&id, &language].iter().all(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        }) {
            return Err("Invalid profile identifier.".into());
        }
        let mut profile = json!({"language":language,"selection":enabled("selection_lookup"),"automaticSelection":enabled("selected_text")});
        if let Some(mode) =
            get("audio_autoplay_mode").filter(|v| matches!(v.as_str(), "off" | "lookup" | "pin"))
        {
            out["audio"][&id]["playback"]["autoplay"] = json!(mode);
        }
        if let Some(volume) = get("audio_volume")
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|v| *v <= 100)
        {
            out["audio"][&id]["playback"]["volume"] = json!(volume);
        }
        if get("audio_priority").is_some() {
            if let Ok(order) = list("audio_priority") {
                let mode = order
                    .iter()
                    .find_map(|s| match s.as_str() {
                        "tts" => Some("auto"),
                        "text-to-speech" => Some("term"),
                        "text-to-speech-reading" => Some("reading"),
                        _ => None,
                    })
                    .unwrap_or("off");
                out["audio"][&id]["playback"]["speech"] = json!(mode);
            }
        }
        if let Some(provider) = get("ocr_provider") {
            profile["paddle"] = json!(provider == "paddle" && language == "tr");
        }
        for key in ["name", "target"] {
            if let Some(value) = get(key).filter(|v| !v.is_empty()) {
                profile[key] = value.into();
            }
        }
        let mut display = json!(DisplayPrefs::default());
        if let Some(margin) = get("cursor_close_margin").and_then(|v| v.parse::<u32>().ok()) {
            display["cursorCloseMargin"] = json!(margin.min(300));
        }
        if let Some(limit) = get("preview_definitions").and_then(|v| v.parse::<u32>().ok()) {
            display["previewDefinitions"] = json!(limit.min(50));
        }
        for (old, new) in [
            ("snap_scrolling", "snapScrolling"),
            ("headword_furigana", "headwordFurigana"),
            ("definition_furigana", "definitionFurigana"),
            ("preview_pitch", "previewPitch"),
            ("pinned_pitch", "pinnedPitch"),
            ("preview_frequency", "previewFrequency"),
            ("pinned_frequency", "pinnedFrequency"),
            ("pinned_sentence", "pinnedSentence"),
            ("parts_of_speech", "previewPartsOfSpeech"),
            ("parts_of_speech", "pinnedPartsOfSpeech"),
        ]
        .into_iter()
        .chain(LABELS)
        {
            if get(old).is_some() {
                display[new] = enabled(old).into();
            }
        }
        for (old, new) in [
            ("shown_grammar", "shownGrammar"),
            ("shown_etymology", "shownEtymology"),
            ("hidden_examples", "hiddenExamples"),
        ] {
            display[new] = json!(list(&format!("{old}_dictionaries"))?);
        }
        let appearance = &mut display["appearance"];
        for (old, new) in [("theme_name", "theme"), ("font_family", "font")] {
            if let Some(value) = get(old) {
                appearance[new] = value.into();
            }
        }
        for (i, key) in [
            "background",
            "foreground",
            "highlight_word",
            "highlight_reading",
        ]
        .iter()
        .enumerate()
        {
            if let Some(value) = get(&format!("custom/color_{key}")) {
                appearance["custom"][i] = value.into();
            }
        }
        for (old, new) in [
            ("font_size_header", "headingSize"),
            ("font_size_reading", "readingSize"),
            ("font_size_sentence", "sentenceSize"),
            ("font_size_definitions", "bodySize"),
            ("scale", "scale"),
            ("furigana_scale", "ruby"),
        ] {
            if let Some(n) = get(old).and_then(|v| v.parse::<u16>().ok()) {
                appearance[new] = n.into();
            }
        }
        profile["display"] = display;
        if let Some(mut item) = get("translation")
            .and_then(|s| serde_json::from_str::<wordcel_web::translation::Settings>(&s).ok())
        {
            item.enabled = get("translation_enabled").is_none() || enabled("translation_enabled");
            item.auto_sentences = enabled("auto_translate_sentences");
            item.auto_miss = enabled("auto_translate_miss");
            if item.provider == "server" {
                item.auto_start = true;
            } else if let Some(shared) = get("translation_connection").filter(|s| !s.is_empty()) {
                for (key, value) in [("endpoint", &mut item.endpoint), ("model", &mut item.model)] {
                    if let Some(v) = ini.get(&format!("connections/translation/{shared}/{key}")) {
                        *value = v;
                    }
                }
            }
            if item.validate().is_ok() {
                out["translation"][&id] = json!(item);
            }
        }
        if ["enabled", "model", "deck", "connection", "fields"]
            .iter()
            .any(|key| get(&format!("anki/{key}")).is_some())
        {
            let shared = get("anki/connection").filter(|s| !s.is_empty());
            let connection = |key: &str| match &shared {
                Some(name) => ini.get(&format!("connections/anki/{name}/{key}")),
                None => get(&format!("anki/{key}")),
            };
            let endpoint = connection("endpoint").unwrap_or_default();
            let fields: std::collections::BTreeMap<String, String> = get("anki/fields")
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default();
            let decks: Vec<String> = get("anki/duplicate_decks")
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default();
            let tags = get("anki/tags").unwrap_or_else(|| "wordcel".into());
            let mut options: anki::Settings = serde_json::from_value(json!({
                "enabled": enabled("anki/enabled") && wordcel_web::anki::endpoint(&endpoint).is_ok()
                    && (shared.is_none() || !endpoint.is_empty()),
                "endpoint": endpoint, "key": connection("api_key"),
                "deck": get("anki/deck").unwrap_or_default(), "model":get("anki/model").unwrap_or_default(),
                "fields":fields,"tags":tags.split_whitespace().collect::<Vec<_>>(),
                "allow":get("anki/duplicate_action").as_deref()==Some("allow"),
                "duplicates":{"scope":get("anki/duplicate_scope").as_deref().unwrap_or("deck"),"decks":decks,
                    "all_models":enabled("anki/check_all_models")}
            }))?;
            options.enabled &= options.valid();
            profile["anki"] = json!(options);
        }
        if get("dictionaries/order").is_some() {
            out["dictionaries"][&id] = json!({"order":list("dictionaries/order")?,"disabled":list("dictionaries/disabled")?});
        }
        for (old, new) in [
            ("hotkey", "search"),
            ("translation_hotkey", "translate"),
            ("hover_hotkey", "hover"),
            ("copy_hover_hotkey", "copyHover"),
            ("copy_hotkey", "grab"),
            ("popup/back_shortcut", "back"),
            ("popup/replay_shortcut", "replay"),
            ("popup/history_shortcut", "history"),
            ("anki/shortcut", "anki"),
        ] {
            if let Some(binding) = get(old) {
                out["shortcuts"][&id][new] = chord(&binding).unwrap_or_default().into();
            }
        }
        let bindings = get("scan_bindings");
        let refresh = !enabled("freeze_while_held");
        if bindings.is_some() || !refresh {
            let hold = bindings.as_deref().and_then(activation);
            out["scanKeys"][&id] = json!({"manual_only":bindings.is_some() && hold.is_none(),
                "hold":hold.unwrap_or_else(||"Shift,Middle".into()),"pin":"Click","dismiss":"Escape","refresh":refresh});
        }
        out["profiles"][&id] = profile;
    }
    Ok(out)
}

pub(super) fn import(path: &Path, root: &Path) -> Result<()> {
    let target = root.join("settings.json");
    if target.try_exists()? {
        return Err("Choose a new developer data directory to import settings.".into());
    }
    let settings = convert(&Ini::parse(&fs::read_to_string(path)?))?;
    fs::create_dir_all(root)?;
    let mut temp = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(&mut temp, &settings)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(target)?;
    Ok(())
}
