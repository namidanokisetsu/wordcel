use crate::Message;
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use serde_json::Value;
use std::collections::BTreeMap;
use tao::event_loop::EventLoopProxy;

pub type Bindings = BTreeMap<String, String>;
type Map = BTreeMap<u32, (HotKey, String)>;

pub fn uses_chord<'a>(bindings: impl Iterator<Item = &'a str>, chord: &str) -> bool {
    let key = chord.parse::<HotKey>().unwrap();
    bindings
        .filter_map(|value| value.parse::<HotKey>().ok())
        .any(|binding| binding.id == key.id)
}

pub fn supported(name: &str) -> bool {
    matches!(
        name,
        "back" | "replay" | "search" | "hover" | "copyHover" | "grab" | "scan" | "next" | "previous"
    )
}

fn parse(bindings: &Bindings) -> Result<Map, &'static str> {
    let mut map = Map::new();
    let mut ids = std::collections::BTreeSet::new();
    if !bindings.contains_key("back") {
        ids.insert("Alt+ArrowLeft".parse::<HotKey>().unwrap().id);
    }
    for (name, chord) in bindings {
        let popup = matches!(name.as_str(), "back" | "replay");
        if !supported(name) {
            return Err("Unknown shortcut.");
        }
        if chord.is_empty() {
            continue;
        }
        let key = chord.parse::<HotKey>().map_err(|_| "Invalid shortcut.")?;
        if !popup
            && key.mods.is_empty()
            && !matches!(
                chord.as_str(),
                "F1" | "F2"
                    | "F3"
                    | "F4"
                    | "F5"
                    | "F6"
                    | "F7"
                    | "F8"
                    | "F9"
                    | "F10"
                    | "F11"
                    | "F12"
            )
        {
            return Err("Use a modifier or a function key.");
        }
        if !ids.insert(key.id) {
            return Err("Choose distinct shortcuts.");
        }
        if !popup {
            map.insert(key.id, (key, name.clone()));
        }
    }
    Ok(map)
}

#[derive(Default)]
pub struct Owner {
    manager: Option<GlobalHotKeyManager>,
    active: Map,
    profiles: Vec<String>,
    current: String,
}

impl Owner {
    pub fn start(proxy: EventLoopProxy<Message>) -> Self {
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() == HotKeyState::Pressed {
                let _ = proxy.send_event(Message::Shortcut(event.id()));
            }
        }));
        Self::default()
    }
    pub fn command(&self, id: u32) -> Option<String> {
        let action = self.active.get(&id)?.1.as_str();
        match action {
            "next" | "previous" => {
                let i = self.profiles.iter().position(|v| v == &self.current)?;
                let n = self.profiles.len();
                let next = (i + if action == "next" { 1 } else { n - 1 }) % n;
                Some(format!("select:{}", self.profiles[next]))
            }
            _ => Some(action.into()),
        }
    }
    pub fn chord(&self, id: u32) -> Option<String> {
        self.active.get(&id).map(|(key, _)| key.to_string())
    }
    pub fn restore(&mut self, data: &Value) -> Result<(), &'static str> {
        if let Some(names) = data["languages"].as_array() {
            self.profiles = names
                .iter()
                .filter_map(|s| s.as_str().map(String::from))
                .collect();
            self.current = data["language"].as_str().unwrap_or_default().into();
        }
        let bindings = serde_json::from_value(data["shortcuts"].clone()).unwrap_or_default();
        let result = self.apply(&bindings);
        if result.is_err() {
            let _ = self.apply(&Bindings::new());
            let mut available = Bindings::new();
            for (name, chord) in bindings {
                available.insert(name.clone(), chord);
                if self.apply(&available).is_err() {
                    available.remove(&name);
                }
            }
        }
        result
    }
    pub fn apply(&mut self, bindings: &Bindings) -> Result<(), &'static str> {
        let next = parse(bindings)?;
        if next.is_empty() && self.active.is_empty() {
            return Ok(());
        }
        if self.manager.is_none() {
            self.manager = Some(GlobalHotKeyManager::new().map_err(|_| "Shortcuts unavailable.")?);
        }
        let manager = self.manager.as_ref().unwrap();
        let mut added = Vec::new();
        for (id, (key, _)) in &next {
            if self.active.contains_key(id) {
                continue;
            }
            if manager.register(*key).is_err() {
                for key in added {
                    let _ = manager.unregister(key);
                }
                return Err("Shortcut already in use.");
            }
            added.push(*key);
        }
        for (id, (key, _)) in &self.active {
            if !next.contains_key(id) {
                let _ = manager.unregister(*key);
            }
        }
        self.active = next;
        Ok(())
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.apply(&Bindings::new());
    }
}

#[test]
fn shortcuts_follow_profile_order_and_reject_reordered_duplicates() {
    let bindings = Bindings::from([
        ("search".into(), "Control+Shift+KeyD".into()),
        ("next".into(), "Control+PageDown".into()),
        ("previous".into(), "Control+PageUp".into()),
        ("scan".into(), "".into()),
        ("replay".into(), "Shift+KeyA".into()),
    ]);
    let mut owner = Owner::default();
    owner.active = parse(&bindings).unwrap();
    owner.profiles = vec!["ja".into(), "en".into(), "tr".into()];
    owner.current = "ja".into();
    assert_eq!(owner.active.len(), 3);
    for (key, expected) in [
        ("Control+PageDown", "select:en"),
        ("Control+PageUp", "select:tr"),
    ] {
        assert_eq!(
            owner.command(key.parse::<HotKey>().unwrap().id).unwrap(),
            expected
        );
    }
    let mut next = bindings;
    for key in ["Alt+ArrowLeft", "Shift+KeyA"] {
        next.insert("scan".into(), key.into());
        assert!(parse(&next).is_err());
    }
    next.insert("scan".into(), "Shift+Control+KeyD".into());
    assert!(parse(&next).is_err());
    owner.active.clear();
}
