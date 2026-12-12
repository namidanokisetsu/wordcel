pub use super::platform::visible;
use super::{
    platform::{left_button, pressed, Display},
    Recognizer, Scan,
};
use crate::{Action, Message};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
    mpsc::{self, Sender},
    Arc,
};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;

static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct Keys {
    #[serde(default)]
    scroll: bool,
    hold: String,
    pin: String,
    dismiss: String,
}
impl Default for Keys {
    fn default() -> Self {
        Self {
            scroll: false,
            hold: "Shift".into(),
            pin: "Click".into(),
            dismiss: "Escape".into(),
        }
    }
}
fn codes(name: &str) -> Option<(u16, u16)> {
    Some(match name {
        "ShiftLeft" => (160, 56),
        "ShiftRight" => (161, 60),
        "ControlLeft" => (162, 59),
        "ControlRight" => (163, 62),
        "AltLeft" => (164, 58),
        "AltRight" => (165, 61),
        "Escape" => (27, 53),
        "Space" => (32, 49),
        "Tab" => (9, 48),
        _ if name.starts_with('F') => {
            let n = name[1..].parse::<usize>().ok()?.checked_sub(1)?;
            let mac = *[122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111].get(n)?;
            if name != format!("F{}", n + 1) {
                return None;
            }
            (112 + n as u16, mac)
        }
        _ => {
            let key = name.strip_prefix("Key")?;
            if key.len() != 1 || !key.as_bytes()[0].is_ascii_uppercase() {
                return None;
            }
            let win = key.as_bytes()[0];
            (
                win.into(),
                [
                    0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9,
                    13, 7, 16, 6,
                ][(win - b'A') as usize],
            )
        }
    })
}
fn is_pressed(name: &str) -> bool {
    match name {
        "Shift" => pressed(160, 56) || pressed(161, 60),
        "Click" => left_button(),
        _ => codes(name).is_some_and(|(win, mac)| pressed(win, mac)),
    }
}
impl Keys {
    pub fn valid(&self) -> bool {
        let keys = [&self.hold, &self.pin, &self.dismiss];
        keys.iter().enumerate().all(|(i, k)| {
            (codes(k).is_some() || (i == 0 && *k == "Shift") || (i == 1 && *k == "Click"))
                && !keys[..i].contains(k)
                && !(self.hold == "Shift" && i > 0 && k.starts_with("Shift"))
        })
    }
}
#[test]
fn scan_bindings() {
    let mut keys = Keys::default();
    assert!(keys.valid());
    keys.pin = "ShiftLeft".into();
    assert!(!keys.valid());
    keys.hold = "F8".into();
    assert!(keys.valid());
    keys.dismiss = "F8".into();
    assert!(!keys.valid());
    for invalid in ["F0", "F13", "F08", "Keyz", "Click", ""] {
        keys.dismiss = invalid.into();
        assert!(!keys.valid());
    }
}

pub enum Event {
    Start(String, Keys),
    Hide,
    Pin,
    Unpin,
    #[cfg(windows)]
    Scroll(i32),
    End(Option<String>),
}

pub struct Session {
    pub id: u64,
    pub generation: Arc<AtomicU64>,
    pub pinned: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stopped.store(true, SeqCst)
    }
}

impl Session {
    pub fn start(
        language: String,
        keys: Keys,
        commands: Sender<Action>,
        proxy: EventLoopProxy<Message>,
    ) -> Self {
        let id = NEXT.fetch_add(1, SeqCst);
        let stopped = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));
        let pinned = Arc::new(AtomicBool::new(false));
        let session = Self {
            pinned: pinned.clone(),
            id,
            generation: generation.clone(),
            stopped: stopped.clone(),
        };
        let (request, rx) = mpsc::channel::<(u64, Display)>();
        let (result, frames) = mpsc::channel();
        let token = generation.clone();
        let stop = stopped.clone();
        let code = language.clone();
        std::thread::spawn(move || {
            let engine = match Recognizer::new(&code) {
                Ok(engine) => engine,
                Err(e) => {
                    let _ = result.send((0, Err(e.to_string())));
                    return;
                }
            };
            for (ticket, screen) in rx {
                if stop.load(SeqCst) {
                    break;
                }
                if token.load(SeqCst) != ticket {
                    continue;
                }
                let scan = screen
                    .capture()
                    .and_then(|image| Scan::recognize(&engine, image))
                    .map_err(|e| e.to_string());
                if result.send((ticket, scan)).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let send = |event| proxy.send_event(Message::Live(id, event)).is_ok();
            #[cfg(windows)]
            let mut navigation = super::windows::navigation::Navigation::default();
            let mut display = None;
            let mut frame = None;
            let mut last = None;
            let mut mouse = is_pressed(&keys.pin);
            let mut ticket = 0;
            let mut cursor = None;
            let mut escape = is_pressed(&keys.dismiss);
            while !stopped.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(16));
                let esc = is_pressed(&keys.dismiss);
                let dismiss = esc && !escape;
                escape = esc;
                if dismiss {
                    if pinned.load(SeqCst) {
                        if !send(Event::Unpin) {
                            break;
                        }
                        continue;
                    }
                    send(Event::End(None));
                    break;
                }
                if pinned.load(SeqCst) {
                    #[cfg(windows)]
                    if keys.scroll {
                        navigation.poll(|key| {
                            send(Event::Scroll(key));
                        });
                    }
                    mouse = is_pressed(&keys.pin);
                    continue;
                }
                #[cfg(windows)]
                navigation.clear();
                let down = is_pressed(&keys.pin);
                let clicked = down && !mouse;
                mouse = down;
                while let Ok((key, value)) = frames.try_recv() {
                    if key == 0 || key == ticket {
                        match value {
                            Ok(scan) => frame = Some(scan),
                            Err(e) => {
                                send(Event::End(Some(e)));
                                return;
                            }
                        }
                    }
                }
                if !is_pressed(&keys.hold) {
                    if display.take().is_some() {
                        generation.store(0, SeqCst);
                        ticket = 0;
                        frame = None;
                        last = None;
                        if !send(Event::Hide) {
                            break;
                        }
                    }
                    continue;
                }
                let Ok((screen, point)) = Display::pointer() else {
                    send(Event::End(Some("Screen unavailable.".into())));
                    break;
                };
                if display != Some(screen) {
                    if display.is_some() {
                        send(Event::Hide);
                    }
                    #[cfg(windows)]
                    navigation.remember();
                    display = Some(screen);
                    ticket = NEXT.fetch_add(1, SeqCst);
                    generation.store(ticket, SeqCst);
                    frame = None;
                    cursor = None;
                    last = None;
                    if request.send((ticket, screen)).is_err() {
                        if let Ok((_, Err(e))) = frames.recv() {
                            send(Event::End(Some(e)));
                        }
                        break;
                    }
                }
                let Some(scan) = &frame else { continue };
                if clicked && cursor == Some(point) && last.is_some() {
                    pinned.store(true, SeqCst);
                    if !send(Event::Pin) {
                        break;
                    }
                    continue;
                }
                if cursor == Some(point) {
                    continue;
                }
                cursor = Some(point);
                if let Some(mut selection) = scan.select(screen.pixel(point, scan.size), &language)
                {
                    let identity = (selection.text.clone(), selection.start, selection.end);
                    if last.as_ref() == Some(&identity) {
                        continue;
                    }
                    last = Some(identity);
                    selection.generation = NEXT.fetch_add(1, SeqCst);
                    generation.store(selection.generation, SeqCst);
                    selection.anchor = Some(screen.anchor(point, selection.vertical));
                    if commands.send(Action::Scanned(Ok(selection))).is_err() {
                        break;
                    }
                } else if last.take().is_some() {
                    generation.store(0, SeqCst);
                    send(Event::Hide);
                }
            }
        });
        session
    }
}
