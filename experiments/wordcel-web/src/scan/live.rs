use super::area::Region;
pub use super::platform::{exclude, visible};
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

pub const PEEK_DELAY: Duration = Duration::from_millis(450);
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct Keys {
    #[serde(default)]
    scroll: bool,
    #[serde(default)]
    pub manual_only: bool,
    #[serde(default = "live_refresh")]
    pub refresh: bool,
    #[serde(default)]
    reserve: bool,
    hold: String,
    pin: String,
    dismiss: String,
}
fn live_refresh() -> bool {
    true
}
impl Default for Keys {
    fn default() -> Self {
        Self {
            scroll: false,
            manual_only: false,
            refresh: live_refresh(),
            reserve: false,
            hold: "Shift,Middle".into(),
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
        "Control" => pressed(162, 59) || pressed(163, 62),
        "Alt" => pressed(164, 58) || pressed(165, 61),
        "Meta" => pressed(91, 55) || pressed(92, 54),
        "Middle" => super::platform::mouse_button(2),
        "Mouse4" => super::platform::mouse_button(3),
        "Mouse5" => super::platform::mouse_button(4),
        "Click" => left_button(),
        _ => codes(name).is_some_and(|(win, mac)| pressed(win, mac)),
    }
}

#[cfg(windows)]
pub fn snipping() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};
    if pressed(44, 0) || (is_pressed("Meta") && is_pressed("Shift") && is_pressed("KeyS")) {
        return true;
    }
    let mut name = [0; 128];
    let length = unsafe { GetClassNameW(GetForegroundWindow(), &mut name) };
    String::from_utf16_lossy(&name[..length as usize]).starts_with("ScreenClipping")
}

#[cfg(not(windows))]
pub fn snipping() -> bool {
    false
}

fn held(binding: &str, mut down: impl FnMut(&str) -> bool) -> bool {
    binding
        .split(',')
        .any(|group| group.split('+').all(&mut down))
}

impl Keys {
    pub fn down(&self) -> bool {
        held(&self.hold, is_pressed)
    }
    pub fn background(&self) -> bool {
        // Do not turn Ctrl+Shift+D and other global chords into a screen capture.
        self.hold.split(',').any(|group| {
            group.split('+').all(is_pressed)
                && ["Control", "Alt", "Meta"]
                    .into_iter()
                    .all(|key| !is_pressed(key) || group.split('+').any(|part| part == key))
        })
    }
    #[cfg(windows)]
    fn reserved(&self) -> Vec<u16> {
        if !self.reserve {
            return vec![];
        }
        self.hold
            .split(',')
            .chain([self.pin.as_str(), self.dismiss.as_str()])
            .filter(|key| key.starts_with('F'))
            .filter_map(|key| codes(key).map(|pair| pair.0))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    pub fn valid(&self) -> bool {
        if self.pin == self.dismiss
            || codes(&self.dismiss).is_none()
            || (self.pin != "Click" && codes(&self.pin).is_none())
        {
            return false;
        }
        self.hold.split(',').all(|group| {
            let mut used = std::collections::HashSet::new();
            group.split('+').all(|key| {
                let valid = match key {
                    "Shift" | "Alt" | "Control" | "Meta" => true,
                    "Middle" | "Mouse4" | "Mouse5" => key == group,
                    _ => codes(key).is_some(),
                };
                valid
                    && used.insert(key)
                    && [&self.pin, &self.dismiss].iter().all(|other| {
                        *other != key
                            && !(matches!(key, "Shift" | "Alt" | "Control")
                                && other.starts_with(key))
                    })
            })
        })
    }
}
#[test]
fn overlapping_scan_bindings() {
    let mut keys = Keys {
        hold: "Control+Shift,Middle".into(),
        ..Default::default()
    };
    assert!(keys.valid());
    let mut previous = false;
    let mut starts = 0;
    for active in [
        &["Control"][..],
        &["Control", "Shift"],
        &["Middle", "Shift", "Control"],
        &["Middle"],
        &[],
    ] {
        let now = held(&keys.hold, |key| active.contains(&key));
        starts += usize::from(now && !previous);
        previous = now;
    }
    assert_eq!(starts, 1);
    assert!(!previous);
    for value in [
        "Shift+Middle",
        "Mouse4+Mouse5",
        "Control+",
        "Shift+Shift",
        "Foo",
        "Escape",
        "",
    ] {
        keys.hold = value.into();
        assert!(!keys.valid());
    }
}

#[cfg(windows)]
#[test]
fn reserve_only_standalone_function_keys() {
    let mut keys = Keys {
        hold: "Control+F4,F8,Middle".into(),
        pin: "F9".into(),
        dismiss: "F10".into(),
        ..Default::default()
    };
    assert!(keys.reserved().is_empty());
    keys.reserve = true;
    assert_eq!(keys.reserved(), [119, 120, 121]);
}

#[test]
fn scan_bindings() {
    let mut keys = Keys::default();
    assert!(keys.valid());
    assert!(keys.refresh);
    let mut saved = serde_json::json!({"hold":"Shift","pin":"Click","dismiss":"Escape"});
    assert!(
        serde_json::from_value::<Keys>(saved.clone())
            .unwrap()
            .refresh
    );
    saved["refresh"] = false.into();
    assert!(!serde_json::from_value::<Keys>(saved).unwrap().refresh);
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

type Request = (u64, Display, bool, Option<[i32; 2]>);

pub enum Event {
    Start(super::Provider, Keys, bool, bool),
    Capture(u64, Display, bool, Sender<Request>),
    Copied(std::result::Result<String, String>),
    Hide,
    Pin {
        focus: bool,
    },
    Unpin,
    Released,
    #[cfg(windows)]
    Scroll(i32),
    End(Option<String>),
}

pub struct Session {
    pub id: u64,
    pub restore_search: bool,
    pub peek_until: Option<std::time::Instant>,
    pub generation: Arc<AtomicU64>,
    pub pinned: Arc<AtomicBool>,
    #[cfg(windows)]
    click_keys: Option<Keys>,
    stopped: Arc<AtomicBool>,
    pub region: Option<Region>,
    pub excluded: bool,
    capture: Sender<Request>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stopped.store(true, SeqCst)
    }
}

impl Session {
    #[cfg(windows)]
    pub fn watch_click(&self, shown: u64, proxy: &EventLoopProxy<Message>) {
        if self.pinned.load(SeqCst) {
            super::windows::click::disarm();
            return;
        }
        let Some(keys) = self.click_keys.clone() else {
            return;
        };
        let id = self.id;
        let generation = self.generation.clone();
        let pinned = self.pinned.clone();
        let proxy = proxy.clone();
        super::windows::click::arm(move || {
            if generation.load(SeqCst) != shown || !keys.background() || pinned.swap(true, SeqCst) {
                return false;
            }
            if proxy
                .send_event(Message::Live(id, Event::Pin { focus: true }))
                .is_err()
            {
                pinned.store(false, SeqCst);
                return false;
            }
            true
        });
    }

    pub fn copy_area(&self, window: &tao::window::Window) {
        if let Some(region) = self.region {
            if let Some(screen) = window
                .available_monitors()
                .filter_map(|m| Display::from_handle(&m).ok())
                .find(|s| region.screen.same_monitor(*s))
            {
                if !self.excluded || self.pinned.load(SeqCst) {
                    visible(window, false);
                }
                let _ = self.capture.send((0, screen, true, None));
            }
        }
    }
    pub fn start(
        provider: super::Provider,
        keys: Keys,
        screenshot: bool,
        automatic: bool,
        restore_search: bool,
        region: Option<Region>,
        excluded: bool,
        commands: Sender<Action>,
        proxy: EventLoopProxy<Message>,
    ) -> Self {
        let id = NEXT.fetch_add(1, SeqCst);
        let stopped = Arc::new(AtomicBool::new(false));
        let generation = Arc::new(AtomicU64::new(0));
        let pinned = Arc::new(AtomicBool::new(false));
        let (request, rx) = mpsc::channel::<Request>();
        let session = Self {
            restore_search,
            peek_until: None,
            region,
            excluded,
            capture: request.clone(),
            pinned: pinned.clone(),
            #[cfg(windows)]
            click_keys: (keys.pin == "Click").then(|| keys.clone()),
            id,
            generation: generation.clone(),
            stopped: stopped.clone(),
        };

        let (result, frames) = mpsc::channel();
        let active = Arc::new(AtomicU64::new(0));
        let token = active.clone();
        let stop = stopped.clone();
        let language = provider.language.clone();
        let errors = proxy.clone();
        std::thread::spawn(move || {
            let engine = match Recognizer::new(&provider) {
                Ok(engine) => engine,
                Err(e) => {
                    let _ = errors.send_event(Message::Live(id, Event::End(Some(e.to_string()))));
                    return;
                }
            };
            let mut frozen = None;
            let mut previous_ticket = None;
            for (ticket, screen, regional, moved) in rx {
                if stop.load(SeqCst) {
                    break;
                }
                if ticket == 0 {
                    if let Some(region) = region {
                        let text = region
                            .capture(screen)
                            .and_then(|image| engine.scan(image))
                            .map(|blocks| wordcel_web::region::passage(&blocks))
                            .map_err(|e| e.to_string());
                        let _ = errors.send_event(Message::Live(id, Event::Copied(text)));
                    }
                    continue;
                }
                if token.load(SeqCst) != ticket {
                    continue;
                }
                let scan = (|| {
                    if regional {
                        frozen = None;
                        return Scan::recognize(
                            &engine,
                            region.unwrap().capture(screen)?,
                            screenshot,
                        )
                        .map(Some);
                    }
                    if let Some(point) = moved {
                        let image = frozen.as_ref().ok_or("Missing frozen screen")?;
                        return Scan::pointed(
                            &engine,
                            Arc::clone(image),
                            screen,
                            point,
                            screenshot,
                        )
                        .map(Some);
                    }
                    #[cfg(windows)]
                    let (image, duplicated) = screen.capture_for_scan()?;
                    #[cfg(target_os = "macos")]
                    let image = screen.capture()?;
                    // Paddle retains the pixels for crop expansion. A refresh of the
                    // same capture needs no inference while still inside that crop.
                    if previous_ticket == Some(ticket) && frozen.as_deref() == Some(&image) {
                        return Ok(None);
                    }
                    let point = Display::pointer()
                        .ok()
                        .filter(|(s, _)| *s == screen)
                        .map(|(_, p)| p);
                    let recognize = |image: image::DynamicImage| -> wordcel_web::Result<_> {
                        if let Some(p) = point.filter(|_| provider.paddle) {
                            let pixels = Arc::new(image);
                            let scan =
                                Scan::pointed(&engine, pixels.clone(), screen, p, screenshot)?;
                            Ok((scan, Some(pixels)))
                        } else {
                            Ok((Scan::recognize(&engine, image, screenshot)?, None))
                        }
                    };
                    let primary = recognize(image)?;
                    // A fullscreen video overlay can be absent from an otherwise valid DXGI frame.
                    #[cfg(windows)]
                    let primary = if let Some(p) = point.filter(|p| {
                        duplicated
                            && primary.0.select(*p, &provider.language).is_none()
                            && !stop.load(SeqCst)
                            && token.load(SeqCst) == ticket
                            && Display::pointer().is_ok_and(|(current, _)| current == screen)
                    }) {
                        screen
                            .desktop_pixels()
                            .and_then(recognize)
                            .ok()
                            .filter(|(scan, _)| scan.select(p, &provider.language).is_some())
                            .unwrap_or(primary)
                    } else {
                        primary
                    };
                    frozen = primary.1;
                    previous_ticket = Some(ticket);
                    Ok(Some(primary.0))
                })()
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
            #[cfg(windows)]
            let reserved = keys.reserved();
            let mut refresh = None;
            let mut display = None;
            let mut frame = None;
            let mut last = None;
            let mut peeking = false;
            let mut mouse = is_pressed(&keys.pin);
            let mut ticket = 0;
            let mut cursor = None;
            let mut escape = is_pressed(&keys.dismiss);
            while !stopped.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(16));
                #[cfg(windows)]
                {
                    if !navigation.reserve(&reserved) {
                        send(Event::End(Some("Fullscreen key already in use.".into())));
                        break;
                    }
                    navigation.poll(keys.scroll && pinned.load(SeqCst), |key| {
                        send(Event::Scroll(key));
                    });
                }
                let esc = is_pressed(&keys.dismiss);
                let dismiss = esc && !escape;
                #[cfg(windows)]
                let dismiss = navigation.edge(codes(&keys.dismiss).map(|p| p.0), dismiss);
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
                    peeking = false;
                    mouse = is_pressed(&keys.pin);
                    continue;
                }
                let down = is_pressed(&keys.pin);
                let clicked = down && !mouse;
                #[cfg(windows)]
                let clicked = navigation.edge(codes(&keys.pin).map(|p| p.0), clicked);
                mouse = down;
                let hold = keys.background();
                if automatic && !hold {
                    // Freeze the displayed lookup while the pointer travels to the preview.
                    if !peeking {
                        peeking = true;
                        display = None;
                        if !send(Event::Released) {
                            break;
                        }
                    }
                    continue;
                }
                peeking = false;
                let pointer = if hold || region.is_some() {
                    match Display::pointer() {
                        Ok(value) => Some(value),
                        Err(_) => {
                            send(Event::End(Some("Screen unavailable.".into())));
                            break;
                        }
                    }
                } else {
                    None
                };
                let local =
                    pointer.and_then(|(screen, point)| region.and_then(|r| r.local(screen, point)));
                if !hold && local.is_none() {
                    if display.take().is_some() {
                        generation.store(0, SeqCst);
                        ticket = 0;
                        active.store(0, SeqCst);
                        frame = None;
                        last = None;
                        if !send(Event::Hide) {
                            break;
                        }
                    }
                    continue;
                }
                let (screen, point) = pointer.unwrap();
                let regional = !hold;
                let changed = display != Some((screen, regional));
                // Held Windows clicks belong to the hook, including sub-frame taps.
                #[cfg(windows)]
                let clicked = clicked && (regional || keys.pin != "Click");
                // Pin what was visible at the click, even when a refresh just arrived.
                if !changed && clicked && cursor == Some(point) && last.is_some() {
                    pinned.store(true, SeqCst);
                    if !send(Event::Pin { focus: false }) {
                        break;
                    }
                    continue;
                }
                while let Ok((key, value)) = frames.try_recv() {
                    if changed || key != ticket {
                        continue;
                    }
                    match value {
                        Ok(update) => {
                            refresh = Some(std::time::Instant::now());
                            if let Some(scan) = update {
                                frame = Some(scan);
                                cursor = None;
                            }
                        }
                        Err(e) => {
                            send(Event::End(Some(e)));
                            return;
                        }
                    }
                }
                let outside = !regional
                    && frame
                        .as_ref()
                        .is_some_and(|scan| !scan.covers(screen, point));
                if changed || outside {
                    #[cfg(windows)]
                    navigation.remember();
                    display = Some((screen, regional));
                    refresh = None;
                    ticket = NEXT.fetch_add(1, SeqCst);
                    generation.store(ticket, SeqCst);
                    active.store(ticket, SeqCst);
                    frame = None;
                    cursor = None;
                    last = None;
                    if !changed && !keys.refresh {
                        if !send(Event::Hide)
                            || request.send((ticket, screen, false, Some(point))).is_err()
                        {
                            break;
                        }
                    } else if !send(Event::Capture(ticket, screen, regional, request.clone())) {
                        break;
                    }
                    continue;
                }
                if (regional || keys.refresh)
                    && (excluded || last.is_none())
                    && refresh.is_some_and(|t| t.elapsed() >= Duration::from_millis(500))
                {
                    refresh = None;
                    if request.send((ticket, screen, regional, None)).is_err() {
                        break;
                    }
                }
                let Some(scan) = &frame else { continue };
                if cursor == Some(point) {
                    continue;
                }
                cursor = Some(point);
                if let Some(hit) = scan.hit(
                    if regional {
                        local.unwrap()
                    } else {
                        screen.pixel(point, scan.size)
                    },
                    &language,
                ) {
                    // A pointer move within a word should not clone the paragraph or snapshot.
                    if last
                        .as_ref()
                        .is_some_and(|(text, start, end): &(String, usize, usize)| {
                            *start == hit.start && *end == hit.end && text == hit.text
                        })
                    {
                        continue;
                    }
                    let mut selection = scan.selection(hit);
                    last = Some((selection.text.clone(), selection.start, selection.end));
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
