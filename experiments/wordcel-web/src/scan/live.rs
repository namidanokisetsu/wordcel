use super::area::Region;
#[cfg(target_os = "macos")]
use super::macos::HoverMotion;
#[cfg(windows)]
use super::platform::{click, CaptureSource};
pub use super::platform::{exclude, visible};
#[cfg(windows)]
pub use super::platform::{focus_overlay, focusable};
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

use wordcel_web::{
    language::unspaced,
    ocr::{BoundingBox, Hit},
};

struct HoverWord {
    #[cfg(windows)]
    origin: [i32; 2],
    bounds: BoundingBox,
    text: String,
    query: String,
    start: usize,
    end: usize,
}

fn contains_word_point(b: BoundingBox, x: f64, y: f64) -> bool {
    (x - b.center_x).abs() <= b.width / 2. && (y - b.center_y).abs() <= b.height / 2.
}

impl HoverWord {
    fn matches(&self, hit: &Hit<'_>, word: BoundingBox) -> bool {
        let same_text = if unspaced(hit.language) {
            self.start == hit.start && self.end == hit.end && self.text == hit.text
        } else {
            self.query == hit.query
        };
        same_text
            && contains_word_point(self.bounds, word.center_x, word.center_y)
            && contains_word_point(word, self.bounds.center_x, self.bounds.center_y)
    }
}

impl Scan {
    fn hover_hit<'a>(
        &'a self,
        point: [i32; 2],
        language: &'a str,
        last: Option<&HoverWord>,
    ) -> Option<(Hit<'a>, BoundingBox)> {
        self.hit(point, language).or_else(|| {
            // A refreshed box can shrink under the pointer. Only bridge that
            // gap if the word is still present at its original center.
            let old = last?;
            let b = old.bounds;
            if unspaced(language) || !contains_word_point(b, point[0] as f64, point[1] as f64) {
                return None;
            }
            self.hit(
                [b.center_x.round() as i32, b.center_y.round() as i32],
                language,
            )
            .filter(|(hit, word)| old.matches(hit, *word))
        })
    }
}

pub const PEEK_DELAY: Duration = Duration::from_millis(450);
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
pub struct Keys {
    #[serde(default)]
    scroll: bool,
    #[serde(default)]
    pub manual_only: bool,
    #[serde(default)]
    pub auto_copy: bool,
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
            auto_copy: false,
            refresh: live_refresh(),
            reserve: false,
            hold: "Shift,Middle".into(),
            pin: if cfg!(target_os = "macos") {
                "Click,KeyC"
            } else {
                "Click"
            }
            .into(),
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
            .chain(self.pin.split(','))
            .chain([self.dismiss.as_str()])
            .filter(|key| key.starts_with('F'))
            .filter_map(|key| codes(key).map(|pair| pair.0))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn click_pin(&self) -> bool {
        self.pin.split(',').any(|key| key == "Click")
    }

    fn keyboard_pin(&self) -> Option<&str> {
        self.pin.split(',').find(|key| *key != "Click")
    }

    pub fn valid(&self) -> bool {
        let pins: std::collections::HashSet<_> = self.pin.split(',').collect();
        if pins.len() > usize::from(self.click_pin()) + 1
            || pins.len() != self.pin.split(',').count()
            || pins.contains(self.dismiss.as_str())
            || pins
                .iter()
                .any(|key| *key != "Click" && codes(key).is_none())
            || codes(&self.dismiss).is_none()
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
                    && pins
                        .iter()
                        .copied()
                        .chain([self.dismiss.as_str()])
                        .all(|other| {
                            other != key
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

pub enum Request {
    Lookup(u64, Display, bool, Option<[i32; 2]>),
    Copy(Display),
    AutoCopy(Display),
}

#[derive(Default)]
pub struct StableText {
    candidate: String,
    copied: String,
}

impl StableText {
    pub fn observe(&mut self, text: Option<String>, copy: impl FnOnce(&str) -> bool) {
        let Some(text) = text else {
            self.candidate.clear();
            return;
        };
        if text == self.candidate {
            if text.trim().is_empty() {
                self.copied.clear();
            } else if text != self.copied && copy(&text) {
                self.copied.clone_from(&text);
            }
        }
        self.candidate = text;
    }
}

#[test]
fn automatic_copy_requires_stable_new_text() {
    let mut state = StableText::default();
    let mut writes = Vec::new();
    for text in [
        Some("one"),
        Some(" "),
        Some("two"),
        Some("two"),
        None,
        Some("two"),
        Some("two"),
        Some(""),
        Some(""),
        Some("two"),
        Some("two"),
    ] {
        state.observe(text.map(String::from), |text| {
            writes.push(text.to_string());
            true
        });
    }
    assert_eq!(writes, ["two", "two"]);
}

pub enum Event {
    Start(super::Provider, Keys, bool),
    Capture(u64, Display, bool, Sender<Request>),
    Copied(std::result::Result<String, String>),
    AutoCapture,
    AutoText(Option<String>),
    Hide,
    Pin {
        focus: bool,
    },
    Unpin,
    Released,
    #[cfg(target_os = "macos")]
    Moved(HoverMotion),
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
    pub auto_copy: Arc<AtomicBool>,
    pub stable_text: StableText,
    capture: Sender<Request>,
    pending_copy: Arc<AtomicBool>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stopped.store(true, SeqCst);
    }
}

impl Session {
    pub fn copies_automatically(&self) -> bool {
        self.region.is_some() && self.auto_copy.load(SeqCst)
    }

    #[cfg(windows)]
    pub fn watch_click(&self, shown: u64, proxy: &EventLoopProxy<Message>) {
        if self.pinned.load(SeqCst) {
            click::disarm();
            return;
        }
        let Some(keys) = self.click_keys.clone() else {
            return;
        };
        let id = self.id;
        let generation = self.generation.clone();
        let pinned = self.pinned.clone();
        let proxy = proxy.clone();
        let pin = move || {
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
        };
        click::arm(pin);
    }

    pub fn copy_area(&self, window: &tao::window::Window) {
        if let Some(region) = self.region {
            if let Some(screen) = window
                .available_monitors()
                .filter_map(|m| Display::from_handle(&m).ok())
                .find(|s| region.screen.same_monitor(*s))
            {
                if !self.excluded || (self.pinned.load(SeqCst) && !self.copies_automatically()) {
                    visible(window, false);
                }
                let _ = self.capture.send(Request::Copy(screen));
            }
        }
    }
    pub fn auto_capture(
        &mut self,
        window: &tao::window::Window,
        settings: Option<&tao::window::Window>,
    ) {
        if let Some(region) = self.region.filter(|region| {
            self.auto_copy.load(SeqCst)
                && (!region.overlaps(window) || (self.excluded && exclude(window, true)))
                && !settings.is_some_and(|panel| region.overlaps(panel))
        }) {
            if let Some(screen) = window
                .available_monitors()
                .filter_map(|monitor| Display::from_handle(&monitor).ok())
                .find(|screen| region.screen.same_monitor(*screen))
            {
                if self.capture.send(Request::AutoCopy(screen)).is_ok() {
                    return;
                }
            }
        }
        self.stable_text.observe(None, |_| false);
        self.pending_copy.store(false, SeqCst);
    }
    pub fn start(
        provider: super::Provider,
        keys: Keys,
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
        let auto_copy = Arc::new(AtomicBool::new(keys.auto_copy));
        let copying = auto_copy.clone();
        let pending_copy = Arc::new(AtomicBool::new(false));
        let (request, rx) = mpsc::channel::<Request>();
        let session = Self {
            restore_search,
            peek_until: None,
            region,
            excluded,
            auto_copy,
            stable_text: StableText::default(),
            pending_copy: pending_copy.clone(),
            capture: request.clone(),
            pinned: pinned.clone(),
            #[cfg(windows)]
            click_keys: keys.click_pin().then(|| keys.clone()),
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
        let copy_in_flight = pending_copy.clone();
        std::thread::spawn(move || {
            let mut engine = match Recognizer::new(&provider) {
                Ok(engine) => engine,
                Err(e) => {
                    let _ = errors.send_event(Message::Live(id, Event::End(Some(e.to_string()))));
                    return;
                }
            };
            engine.stopped = Some(stop.clone());
            let mut frozen = None;
            let mut last_area = None;
            let mut previous_ticket = None;
            #[cfg(windows)]
            let mut desktop_ticket = None;
            #[cfg(windows)]
            let timing = std::env::var("WORDCEL_TIMING").as_deref() == Ok("1");
            for request in rx {
                if stop.load(SeqCst) {
                    break;
                }
                let (ticket, screen, regional, moved) = match request {
                    Request::Lookup(ticket, screen, regional, moved) => {
                        (ticket, screen, regional, moved)
                    }
                    Request::Copy(screen) => {
                        let text = region
                            .unwrap()
                            .capture(screen)
                            .and_then(|image| engine.scan(image))
                            .map(|blocks| wordcel_web::region::passage(&blocks))
                            .map_err(|e| e.to_string());
                        let _ = errors.send_event(Message::Live(id, Event::Copied(text)));
                        continue;
                    }
                    Request::AutoCopy(screen) => {
                        let text = region.unwrap().capture(screen).and_then(|image| {
                            if let Some((_, text)) = last_area
                                .as_ref()
                                .filter(|(previous, _)| *previous == image)
                            {
                                return Ok(String::clone(text));
                            }
                            let blocks = engine.scan(image.clone())?;
                            let text = wordcel_web::region::passage(&blocks);
                            last_area = Some((image, text.clone()));
                            Ok(text)
                        });
                        let _ = errors.send_event(Message::Live(id, Event::AutoText(text.ok())));
                        copy_in_flight.store(false, SeqCst);
                        continue;
                    }
                };
                if token.load(SeqCst) != ticket {
                    continue;
                }
                let scan = (|| {
                    if regional {
                        frozen = None;
                        return Scan::recognize(&engine, region.unwrap().capture(screen)?)
                            .map(Some);
                    }
                    if let Some(point) = moved {
                        let image = frozen.as_ref().ok_or("Missing frozen screen")?;
                        return Scan::pointed(
                            |image| engine.scan(image),
                            Arc::clone(image),
                            screen,
                            point,
                        )
                        .map(Some);
                    }
                    #[cfg(windows)]
                    let started = std::time::Instant::now();
                    #[cfg(windows)]
                    let (image, source) = if desktop_ticket == Some(ticket) {
                        screen
                            .desktop_pixels()
                            .map(|pixels| (pixels, CaptureSource::Desktop))
                            .or_else(|_| screen.capture_for_scan())?
                    } else {
                        screen.capture_for_scan()?
                    };
                    #[cfg(target_os = "macos")]
                    let image = screen.capture()?;
                    // Paddle retains the pixels for crop expansion. A refresh of the
                    // same capture needs no inference while still inside that crop.
                    if previous_ticket == Some(ticket) && frozen.as_deref() == Some(&image) {
                        #[cfg(windows)]
                        if timing {
                            eprintln!(
                                "scan source={source:?} unchanged elapsed_ms={}",
                                started.elapsed().as_millis()
                            );
                        }
                        return Ok(None);
                    }
                    let point = Display::pointer()
                        .ok()
                        .filter(|(s, _)| *s == screen)
                        .map(|(_, p)| p);
                    let recognize = |image: image::DynamicImage| -> wordcel_web::Result<_> {
                        if let Some(p) = point.filter(|_| provider.paddle) {
                            let pixels = Arc::new(image);
                            let scan = Scan::pointed(
                                |image| engine.scan(image),
                                pixels.clone(),
                                screen,
                                p,
                            )?;
                            Ok((scan, Some(pixels)))
                        } else {
                            Ok((Scan::recognize(&engine, image)?, None))
                        }
                    };
                    let primary = recognize(image)?;
                    // A fullscreen video overlay can be absent from an otherwise valid DXGI frame.
                    #[cfg(windows)]
                    let (primary, source) = if let Some(p) = point.filter(|p| {
                        source == CaptureSource::Duplicated
                            && primary.0.select(*p, &provider.language).is_none()
                            && !stop.load(SeqCst)
                            && token.load(SeqCst) == ticket
                            && Display::pointer().is_ok_and(|(current, _)| current == screen)
                    }) {
                        let fallback = screen
                            .desktop_pixels()
                            .and_then(recognize)
                            .ok()
                            .filter(|(scan, _)| scan.select(p, &provider.language).is_some());
                        match fallback {
                            Some(scan) => (scan, CaptureSource::Desktop),
                            None => (primary, source),
                        }
                    } else {
                        (primary, source)
                    };
                    #[cfg(windows)]
                    {
                        // Keep a working desktop capture for this scan, including when a subtitle clears.
                        if timing {
                            let hit = point
                                .is_some_and(|p| primary.0.hit(p, &provider.language).is_some());
                            eprintln!(
                                "scan source={source:?} hit={hit} elapsed_ms={}",
                                started.elapsed().as_millis()
                            );
                        }
                        desktop_ticket = (source == CaptureSource::Desktop
                            && (desktop_ticket == Some(ticket)
                                || point.is_some_and(|p| {
                                    primary.0.hit(p, &provider.language).is_some()
                                })))
                        .then_some(ticket);
                    }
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
            let mut frame: Option<Scan> = None;
            let mut last: Option<HoverWord> = None;
            let mut peeking = false;
            let click_pin = keys.click_pin();
            let keyboard_pin = keys.keyboard_pin();
            let mut mouse = left_button();
            let mut pin_key_down = keyboard_pin.is_some_and(is_pressed);
            let mut ticket = 0;
            let mut cursor = None;
            let mut escape = is_pressed(&keys.dismiss);
            let copy_interval = Duration::from_millis(500);
            let mut next_copy = std::time::Instant::now();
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
                if region.is_some()
                    && copying.load(SeqCst)
                    && std::time::Instant::now() >= next_copy
                {
                    next_copy = std::time::Instant::now() + copy_interval;
                    if !pending_copy.swap(true, SeqCst) && !send(Event::AutoCapture) {
                        break;
                    }
                }
                if pinned.load(SeqCst) {
                    peeking = false;
                    mouse = left_button();
                    pin_key_down = keyboard_pin.is_some_and(is_pressed);
                    continue;
                }
                let down = left_button();
                let clicked = click_pin && down && !mouse;
                mouse = down;
                let down = keyboard_pin.is_some_and(is_pressed);
                let key_pinned = down && !pin_key_down;
                #[cfg(windows)]
                let key_pinned =
                    navigation.edge(keyboard_pin.and_then(codes).map(|p| p.0), key_pinned);
                pin_key_down = down;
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
                // Held clicks are handled by the Windows hook or the macOS hit window.
                let clicked = clicked && regional;
                // Pin what was visible even if a refresh just reset the cursor cache.
                let at_word = cursor == Some(point);
                #[cfg(target_os = "macos")]
                let at_word = at_word
                    || frame
                        .as_ref()
                        .zip(last.as_ref())
                        .is_some_and(|(scan, word)| {
                            let [x, y] = if regional {
                                local.unwrap()
                            } else {
                                screen.pixel(point, scan.size)
                            };
                            contains_word_point(word.bounds, f64::from(x), f64::from(y))
                        });
                if !changed && (clicked || key_pinned) && at_word && last.is_some() {
                    pinned.store(true, SeqCst);
                    let focus = clicked || cfg!(target_os = "macos");
                    if !send(Event::Pin { focus }) {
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
                            || request
                                .send(Request::Lookup(ticket, screen, false, Some(point)))
                                .is_err()
                        {
                            break;
                        }
                    } else if !send(Event::Capture(ticket, screen, regional, request.clone())) {
                        break;
                    }
                    continue;
                }
                // Keep fixed-region subtitle refreshes, but do not capture stationary hover.
                #[cfg(target_os = "macos")]
                let refresh_here = regional || cursor != Some(point);
                #[cfg(windows)]
                let refresh_here = true;
                if refresh_here
                    && (regional || keys.refresh)
                    && (excluded || last.is_none())
                    && refresh.is_some_and(|t| t.elapsed() >= Duration::from_millis(500))
                {
                    refresh = None;
                    if request
                        .send(Request::Lookup(ticket, screen, regional, None))
                        .is_err()
                    {
                        break;
                    }
                }
                let Some(scan) = &frame else { continue };
                if cursor == Some(point) {
                    continue;
                }
                cursor = Some(point);
                let pixel = if regional {
                    local.unwrap()
                } else {
                    screen.pixel(point, scan.size)
                };
                if let Some((hit, bounds)) = scan.hover_hit(pixel, &language, last.as_ref()) {
                    let same = last.as_ref().filter(|old| old.matches(&hit, bounds));
                    let unchanged = same.is_some_and(|old| {
                        old.start == hit.start && old.end == hit.end && old.text == hit.text
                    });
                    #[cfg(target_os = "macos")]
                    let movement = |generation| {
                        Event::Moved(HoverMotion::new(
                            generation,
                            screen,
                            point,
                            bounds,
                            scan.size,
                            click_pin && !regional,
                        ))
                    };
                    if unchanged {
                        #[cfg(target_os = "macos")]
                        if !send(movement(generation.load(SeqCst))) {
                            break;
                        }
                        continue;
                    }
                    let mut selection = scan.selection(hit);
                    #[cfg(windows)]
                    let origin = same.map_or(point, |old| old.origin);
                    last = Some(HoverWord {
                        #[cfg(windows)]
                        origin,
                        bounds: same.map_or(bounds, |old| old.bounds),
                        text: selection.text.clone(),
                        query: selection.query.clone(),
                        start: selection.start,
                        end: selection.end,
                    });
                    selection.generation = NEXT.fetch_add(1, SeqCst);
                    generation.store(selection.generation, SeqCst);
                    #[cfg(target_os = "macos")]
                    {
                        selection.anchor = Some(screen.anchor(point, selection.vertical));
                        if !send(movement(selection.generation)) {
                            break;
                        }
                    }
                    #[cfg(windows)]
                    {
                        selection.anchor = Some(screen.anchor(origin, selection.vertical));
                    }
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

#[test]
fn refreshed_hover_tracks_one_occurrence_across_crops() {
    use wordcel_web::ocr::{Frame, Paragraph, Word};
    let frame = |left, prefix: &str, term: &str, width| {
        let word = |x| Word {
            text: term.into(),
            bounds: Some(BoundingBox {
                center_x: (x - left) as f64 / 200.,
                center_y: 0.5,
                width,
                height: 0.5,
            }),
            source_start: None,
        };
        Scan {
            size: [400, 100],
            crop: Some([left, 0, left + 200, 100]),
            frame: Frame::new(vec![Paragraph {
                source_lines: vec![],
                full_text: format!("{prefix}{term} {term}"),
                words: vec![word(100), word(160)],
                bounds: None,
                is_vertical: false,
            }])
            .into(),
        }
    };
    let initial = frame(0, "", "var", 0.2);
    let (hit, bounds) = initial.hit([90, 50], "tr").unwrap();
    let last = HoverWord {
        #[cfg(windows)]
        origin: [90, 50],
        bounds,
        text: hit.text.into(),
        query: hit.query.into(),
        start: hit.start,
        end: hit.end,
    };
    let refreshed = frame(20, "bir ", "var", 0.16);
    for x in 81..120 {
        let (hit, word) = refreshed.hover_hit([x, 52], "tr", Some(&last)).unwrap();
        assert_ne!(last.start, hit.start);
        assert!(last.matches(&hit, word));
    }
    assert!(refreshed.hover_hit([130, 52], "tr", Some(&last)).is_none());
    let (hit, word) = refreshed.hover_hit([160, 52], "tr", Some(&last)).unwrap();
    assert!(!last.matches(&hit, word));
    assert!(frame(20, "", "yok", 0.16)
        .hover_hit([81, 52], "tr", Some(&last))
        .is_none());
}
