use super::{windows::Display, Recognizer, Scan};
use crate::{Action, Message};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
    mpsc::{self, Sender},
    Arc,
};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_ESCAPE, VK_LBUTTON, VK_SHIFT,
};

static NEXT: AtomicU64 = AtomicU64::new(1);

pub enum Event {
    Start(String),
    Hide,
    Pin,
    Unpin,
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

fn pressed(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}

impl Session {
    pub fn start(
        language: String,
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
            let mut display = None;
            let mut frame = None;
            let mut last = None;
            let mut mouse = pressed(VK_LBUTTON);
            let mut ticket = 0;
            let mut cursor = None;
            let mut escape = false;
            while !stopped.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(16));
                let esc = pressed(VK_ESCAPE);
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
                    mouse = pressed(VK_LBUTTON);
                    continue;
                }
                let down = pressed(VK_LBUTTON);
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
                if !pressed(VK_SHIFT) {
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
                if clicked && last.is_some() {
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
                if let Some(mut selection) = scan.select(point, &language) {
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

pub fn visible(window: &tao::window::Window, show: bool) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    let hwnd = HWND(window.hwnd() as _);
    // Keep Tao's Search visibility separate from the transient overlay.
    unsafe {
        let flags = if show { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            flags | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}
