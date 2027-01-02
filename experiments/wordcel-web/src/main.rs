#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod desktop;
#[cfg(any(windows, target_os = "macos"))]
mod indicator;
mod instance;
mod placement;
mod popup_window;
#[cfg(any(windows, target_os = "macos"))]
mod scan;
#[cfg(any(windows, target_os = "macos"))]
mod selection;
#[cfg(any(windows, target_os = "macos"))]
mod shortcuts;
#[cfg(any(windows, target_os = "macos"))]
mod tray;

use popup_window::{HoverAnchor, PopupWindow};
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{http::Response, NewWindowResponse, WebContext, WebViewBuilder};

const HOME: &str = "wordcel://localhost/";
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src data:; media-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'";

fn asset(path: &str) -> Response<Cow<'static, [u8]>> {
    let (mime, data): (&str, &[u8]) = match path {
        "/" => (
            "text/html; charset=utf-8",
            include_bytes!("../ui/index.html"),
        ),
        "/audio.js" => ("application/javascript", include_bytes!("../ui/audio.js")),
        "/appearance.js" => (
            "application/javascript",
            include_bytes!("../ui/appearance.js"),
        ),
        "/settings.js" => (
            "application/javascript",
            include_bytes!("../ui/settings.js"),
        ),
        "/popup.js" => ("application/javascript", include_bytes!("../ui/popup.js")),
        "/popup.css" => ("text/css", include_bytes!("../ui/popup.css")),
        "/settings.css" => ("text/css", include_bytes!("../ui/settings.css")),
        "/preview.js" => ("application/javascript", include_bytes!("../ui/preview.js")),
        "/sans.ttf" => (
            "font/ttf",
            include_bytes!("../resources/fonts/NotoSans.ttf"),
        ),
        "/italic.ttf" => (
            "font/ttf",
            include_bytes!("../resources/fonts/NotoSans-Italic.ttf"),
        ),
        "/japanese.ttf" => (
            "font/ttf",
            include_bytes!("../resources/fonts/NotoSansJP.ttf"),
        ),
        "/arabic.ttf" => (
            "font/ttf",
            include_bytes!("../resources/fonts/NotoNaskhArabic.ttf"),
        ),
        _ => {
            return Response::builder()
                .status(404)
                .body(Cow::Borrowed(&[][..]))
                .unwrap()
        }
    };
    Response::builder()
        .header("Content-Type", mime)
        .header("Cache-Control", "no-store")
        .header("Content-Security-Policy", CSP)
        .header("X-Content-Type-Options", "nosniff")
        .body(Cow::Borrowed(data))
        .unwrap()
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Action {
    Resize {
        edge: String,
    },
    Blur,
    Settings {
        open: bool,
    },
    Sample {
        id: u64,
        profile: String,
        word: String,
    },
    #[cfg(any(windows, target_os = "macos"))]
    Shortcuts {
        owner: String,
        bindings: shortcuts::Bindings,
    },
    #[cfg(any(windows, target_os = "macos"))]
    #[serde(skip)]
    RememberRegion(scan::area::Saved),
    #[cfg(any(windows, target_os = "macos"))]
    #[serde(skip)]
    RememberSize([u32; 2]),
    #[cfg(target_os = "macos")]
    #[serde(skip)]
    RememberHoverWidth(u32),
    #[cfg(any(windows, target_os = "macos"))]
    ScanKeys {
        #[serde(default)]
        startup: bool,
        language: String,
        keys: scan::live::Keys,
    },
    #[cfg(any(windows, target_os = "macos"))]
    Scan {
        #[serde(default)]
        automatic: bool,
        language: String,
    },
    #[cfg(any(windows, target_os = "macos"))]
    #[serde(skip)]
    Scanned(std::result::Result<scan::Selection, String>),
    Copy {
        text: String,
    },
    Import {
        owner: String,
    },
    CancelJob,
    Remove {
        owner: String,
        id: String,
    },
    #[serde(skip)]
    Refresh(std::sync::mpsc::Sender<bool>),
    Preferences {
        owner: String,
        order: Vec<String>,
        disabled: Vec<String>,
    },
    #[serde(skip)]
    Archives {
        owner: Option<String>,
        paths: Vec<std::path::PathBuf>,
    },
    #[serde(skip)]
    ArchiveProgress {
        completed: usize,
        total: usize,
    },
    #[serde(skip)]
    JobDone(Option<String>),
    Login {
        enabled: bool,
    },
    Startup {
        preload: bool,
    },
    Profile {
        id: String,
        source: String,
        #[serde(default)]
        lookup: desktop::LookupPrefs,
        #[serde(default)]
        display: desktop::DisplayPrefs,
        operation: String,
        name: String,
        target: String,
    },
    QuickSetup {
        language: String,
        name: String,
    },
    #[serde(skip)]
    SetupDone {
        language: String,
        name: String,
        dictionary: Option<String>,
        error: Option<String>,
    },
    BundlePick {
        export: bool,
    },
    #[serde(skip)]
    BundleFile {
        path: std::path::PathBuf,
        export: bool,
    },
    #[serde(skip)]
    BundleDone {
        export: bool,
        error: Option<String>,
    },
    AudioPick,
    #[serde(skip)]
    AudioFile(std::path::PathBuf),
    #[serde(skip)]
    AudioReady {
        profile: String,
        result: std::result::Result<(std::path::PathBuf, Vec<String>), String>,
    },
    AudioSources {
        owner: String,
        playback: Option<desktop::Playback>,
        preferred: Option<String>,
        #[serde(default)]
        remove: bool,
    },
    Play {
        profile: Option<String>,
        request: u64,
        audio: desktop::AudioRequest,
    },
    StopAudio,
    Ready,
    #[serde(skip)]
    SettingsReady,
    Trace {
        phase: String,
        text: String,
    },
    Painted {
        id: u64,
        elapsed: f64,
        #[serde(default)]
        probe: Option<Value>,
    },
    Lookup {
        preferred: Option<String>,
        #[serde(default)]
        other_profiles: bool,
        #[serde(default)]
        nested: bool,
        id: u64,
        text: String,
        language: String,
        preview: bool,
        offset: usize,
        #[serde(default)]
        vertical: bool,
    },
    PopupCss {
        profile: String,
        open: bool,
    },
    Pin {
        pinned: bool,
        focus: Option<bool>,
    },
    Fit {
        generation: Option<u64>,
        height: Option<u32>,
        anchor: Option<HoverAnchor>,
    },
    Close,
}

enum Message {
    Resize(tao::window::ResizeDirection),
    Blur,
    Settings(bool),
    Activate(instance::Launch, Option<&'static str>),
    #[cfg(any(windows, target_os = "macos"))]
    Selected(u64, String, Option<&'static str>),
    #[cfg(any(windows, target_os = "macos"))]
    Shortcut(u32),
    #[cfg(any(windows, target_os = "macos"))]
    Bind(String, shortcuts::Bindings),
    #[cfg(any(windows, target_os = "macos"))]
    Area(scan::area::Event),
    #[cfg(any(windows, target_os = "macos"))]
    Tray(String),
    #[cfg(any(windows, target_os = "macos"))]
    Live(u64, scan::live::Event),
    PickBundle(bool),
    PickAudio,
    PickArchives(String),
    Result(Value),
    Pin {
        pinned: bool,
        focus: bool,
    },
    Fit(Option<u32>, Option<HoverAnchor>, Option<u64>),
    Close,
}

fn build_view(
    window: &tao::window::Window,
    context: &mut WebContext,
    actions: tao::event_loop::EventLoopProxy<Message>,
    sender: std::sync::mpsc::Sender<Action>,
    writable: bool,
    enable_tray: bool,
    hover: bool,
    settings: bool,
) -> wry::Result<wry::WebView> {
    let view = WebViewBuilder::new_with_web_context(context);
    #[cfg(windows)]
    let view = {
        use wry::WebViewBuilderExtWindows;
        view.with_browser_accelerator_keys(!settings)
    };
    #[cfg(target_os = "macos")]
    let view = view
        .with_transparent(!settings)
        .with_initialization_script("window.wordcelMacOS=true");
    view.with_autoplay(true)
        .with_initialization_script(if settings {
            "window.wordcelSettings=true"
        } else {
            "window.wordcelSettings=false"
        })
        .with_focused(!hover)
        .with_custom_protocol("wordcel".into(), |_, request| asset(request.uri().path()))
        .with_navigation_handler(|url| matches!(url.as_str(), HOME | "http://wordcel.localhost/"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_ipc_handler(move |request| {
            let Ok(action) = serde_json::from_str::<Action>(request.body()) else {
                return;
            };
            match action {
                Action::Ready if settings => {
                    let _ = sender.send(Action::SettingsReady);
                }
                Action::Close if settings => {
                    let _ = actions.send_event(Message::Settings(false));
                }
                Action::Blur | Action::Fit { .. } | Action::Pin { .. } | Action::Resize { .. }
                    if settings => {}
                Action::Resize { edge } => {
                    use tao::window::ResizeDirection::*;
                    let direction = match edge.as_str() {
                        "nw" => NorthWest,
                        "n" => North,
                        "ne" => NorthEast,
                        "e" => East,
                        "se" => SouthEast,
                        "s" => South,
                        "sw" => SouthWest,
                        "w" => West,
                        _ => return,
                    };
                    let _ = actions.send_event(Message::Resize(direction));
                }
                Action::Fit {
                    height,
                    anchor,
                    generation,
                } => {
                    let _ = actions.send_event(Message::Fit(height, anchor, generation));
                }
                Action::Blur if enable_tray => {
                    let _ = actions.send_event(Message::Blur);
                }
                Action::Settings { open } => {
                    let _ = actions.send_event(Message::Settings(open));
                }
                Action::Pin { pinned, focus } => {
                    let _ = actions.send_event(Message::Pin {
                        pinned,
                        focus: focus.unwrap_or(true),
                    });
                }
                Action::BundlePick { export } if writable => {
                    let _ = actions.send_event(Message::PickBundle(export));
                }
                Action::AudioPick => {
                    let _ = actions.send_event(Message::PickAudio);
                }
                Action::Import { owner } if writable => {
                    let _ = actions.send_event(Message::PickArchives(owner));
                }
                #[cfg(any(windows, target_os = "macos"))]
                Action::Shortcuts { owner, bindings } => {
                    let _ = actions.send_event(Message::Bind(owner, bindings));
                }
                #[cfg(any(windows, target_os = "macos"))]
                Action::Close if enable_tray => {
                    let _ = actions.send_event(Message::Tray("hide".into()));
                }
                _ => {
                    let _ = sender.send(action);
                }
            }
        })
        .with_url(HOME)
        .build(window)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--licenses")) {
        print!(
            "{}",
            concat!(
                include_str!("../resources/licenses/GPL-3.0.txt"),
                "\n",
                include_str!("../resources/licenses/noto-sans.txt"),
                "\n",
                include_str!("../resources/licenses/noto-sans-jp.txt"),
                "\n",
                include_str!("../resources/licenses/noto-naskh-arabic.txt"),
                "\n",
                include_str!("../resources/licenses/romkan2.txt"),
                "\n",
                include_str!("../resources/licenses/turkish-analysis.txt"),
                "\n",
                include_str!("../resources/licenses/zeyrek.txt"),
                "\n",
                include_str!("../resources/licenses/zemberek.txt"),
                "\n",
                include_str!("../resources/licenses/wiktionary.txt"),
                "\n",
                include_str!("../resources/licenses/av1oxide.txt")
            )
        );
        return Ok(());
    }
    let options = desktop::Options::parse()?;
    let Some(owner) = instance::acquire(
        &options.root,
        &options.query,
        options.scan,
        options.background,
        options.forwardable(),
    )?
    else {
        return Ok(());
    };
    let mut owner = Some(owner);
    let background = options.background;
    let hover = options.hover || options.scan || background;
    #[cfg(any(windows, target_os = "macos"))]
    let enable_tray = options.report.is_none() && !options.exit_on_close;
    #[cfg(not(any(windows, target_os = "macos")))]
    let enable_tray = false;
    let event_loop = EventLoopBuilder::<Message>::with_user_event().build();
    #[cfg(target_os = "macos")]
    let event_loop = {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        let mut event_loop = event_loop;
        if enable_tray {
            event_loop.set_activation_policy(ActivationPolicy::Accessory);
            event_loop.set_activate_ignoring_other_apps(false);
        }
        event_loop
    };
    let initial_search = enable_tray && !hover;
    #[cfg(target_os = "macos")]
    let minimum_search_width = scan::macos::MINIMUM_POPUP_WIDTH;
    #[cfg(not(target_os = "macos"))]
    let minimum_search_width = 340;
    #[cfg(target_os = "macos")]
    let default_width = scan::macos::DEFAULT_POPUP_WIDTH;
    #[cfg(not(target_os = "macos"))]
    let default_width = 480;
    let mut corner_size = [default_width, 340];
    let builder = WindowBuilder::new();
    #[cfg(target_os = "macos")]
    let builder = builder.with_transparent(true);
    #[cfg(windows)]
    let builder = {
        use tao::platform::windows::WindowBuilderExtWindows;
        builder
            .with_skip_taskbar(true)
            .with_undecorated_shadow(false)
    };
    let window = builder
        .with_decorations(false)
        .with_always_on_top(true)
        .with_visible(!options.scan && !background && !initial_search)
        .with_title("Wordcel Rust Dev · Search")
        .with_focused(!hover)
        .with_inner_size(LogicalSize::new(default_width, 340))
        .build(&event_loop)?;
    #[cfg(any(windows, target_os = "macos"))]
    scan::disable_transitions(&window);
    let input = event_loop.create_proxy();
    let actions = event_loop.create_proxy();
    let mut context = WebContext::new(Some(options.web_data()));
    let (sender, inbox) = std::sync::mpsc::channel();
    let writable = options.writable;
    let commands = sender.clone();
    let worker = sender.clone();
    let mut settings_context =
        WebContext::new(Some(options.web_data().with_file_name("settings-view")));
    let view = build_view(
        &window,
        &mut context,
        actions,
        sender,
        writable,
        enable_tray,
        hover,
        false,
    )?;
    std::thread::spawn(move || {
        if let Err(e) = desktop::serve(options, inbox, worker, input.clone()) {
            eprintln!("Wordcel startup: {e}");
            let _ = input.send_event(Message::Close);
        }
    });
    let activation = event_loop.create_proxy();
    #[cfg(any(windows, target_os = "macos"))]
    let mut tray: Option<tray::Tray> = None;
    #[cfg(any(windows, target_os = "macos"))]
    let mut shortcuts = shortcuts::Owner::start(activation.clone());
    #[cfg(any(windows, target_os = "macos"))]
    let mut selection = selection::Capture::default();
    let mut popup = PopupWindow::default();
    let mut settings_window: Option<(wry::WebView, tao::window::Window)> = None;
    let mut transfers = None::<serde_json::Value>;
    #[cfg(windows)]
    let mut shape_size = None;
    #[cfg(any(windows, target_os = "macos"))]
    let live_proxy = event_loop.create_proxy();
    #[cfg(any(windows, target_os = "macos"))]
    let mut live: Option<scan::live::Session> = None;
    #[cfg(any(windows, target_os = "macos"))]
    let mut shown = 0;
    #[cfg(target_os = "macos")]
    let mut hover_motion: Option<scan::macos::HoverMotion> = None;
    #[cfg(target_os = "macos")]
    let mut click_target = scan::macos::ClickTarget::new(&event_loop)
        .map_err(|error| eprintln!("Wordcel hover target: {error}"))
        .ok();
    #[cfg(any(windows, target_os = "macos"))]
    let mut cursor_margin = None;
    #[cfg(any(windows, target_os = "macos"))]
    let mut resized = false;
    #[cfg(target_os = "macos")]
    let mut resize: Option<scan::macos::PopupResize> = None;
    #[cfg(any(windows, target_os = "macos"))]
    let mut area = scan::area::Area::default();
    #[cfg(any(windows, target_os = "macos"))]
    let mut preload_ocr = true;
    #[cfg(any(windows, target_os = "macos"))]
    let mut provider = scan::Provider::default();
    #[cfg(any(windows, target_os = "macos"))]
    let mut trigger: Option<scan::live::Keys> = None;
    #[cfg(any(windows, target_os = "macos"))]
    let mut held = false;
    #[cfg(any(windows, target_os = "macos"))]
    let mut indicator = indicator::Indicator::default();
    event_loop.run(move |event, target, control| {
        *control = ControlFlow::Wait;
        #[cfg(target_os = "macos")]
        if let Some(drag) = &resize {
            if !window.is_visible() {
                resize = None;
            } else if scan::left_button() {
                if matches!(event, Event::NewEvents(_)) {
                    drag.update(&window);
                }
                *control = ControlFlow::WaitUntil(
                    std::time::Instant::now() + std::time::Duration::from_millis(16),
                );
            } else {
                let [width, height] = drag.update(&window);
                resize = None;
                if live.is_some() {
                    if let Some(width) = width {
                        if popup.set_hover_width(width) {
                            let _ = commands.send(Action::RememberHoverWidth(width));
                        }
                    }
                } else {
                    let size = [
                        width.unwrap_or(corner_size[0]),
                        height.unwrap_or(corner_size[1]),
                    ];
                    if corner_size != size {
                        corner_size = size;
                        let _ = commands.send(Action::RememberSize(size));
                    }
                }
            }
        }
        #[cfg(any(windows, target_os = "macos"))]
        let focused_settings = settings_window
            .as_ref()
            .filter(|(_, panel)| panel.is_focused());
        #[cfg(any(windows, target_os = "macos"))]
        if trigger.is_some() && live.is_none() && !window.is_visible() {
            *control = ControlFlow::WaitUntil(
                std::time::Instant::now() + std::time::Duration::from_millis(12),
            );
        }
        #[cfg(any(windows, target_os = "macos"))]
        indicator.tick(control);
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(session) = live.as_mut().filter(|s| s.peek_until.is_some()) {
            let now = std::time::Instant::now();
            if session.pinned.load(std::sync::atomic::Ordering::SeqCst) {
                session.peek_until = None;
            } else {
                if matches!(event, Event::NewEvents(_)) {
                    if popup_window::contains_cursor(&window) || scan::live::snipping() {
                        session.peek_until = Some(now + scan::live::PEEK_DELAY);
                    } else if session.peek_until.is_some_and(|until| now >= until) {
                        session.peek_until = None;
                        let _ = live_proxy
                            .send_event(Message::Live(session.id, scan::live::Event::End(None)));
                    }
                }
                if matches!(control, ControlFlow::Wait) {
                    *control = ControlFlow::WaitUntil(now + std::time::Duration::from_millis(16));
                }
            }
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let (Some(grace), Some(session)) = (cursor_margin, live.as_ref()) {
            if shown != 0
                && window.is_visible()
                && session.pinned.load(std::sync::atomic::Ordering::SeqCst)
            {
                if matches!(control, ControlFlow::Wait) {
                    *control = ControlFlow::WaitUntil(
                        std::time::Instant::now() + std::time::Duration::from_millis(50),
                    );
                }
                if matches!(event, Event::NewEvents(_)) && !scan::left_button() {
                    if resized {
                        resized = !popup_window::contains_cursor(&window);
                    } else if popup.left(&window, grace) && !scan::live::snipping() {
                        shown = 0;
                        let _ = live_proxy
                            .send_event(Message::Live(session.id, scan::live::Event::End(None)));
                    }
                }
            }
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(keys) = &trigger {
            if matches!(event, Event::NewEvents(_)) && live.is_none() && !window.is_visible() {
                let down = keys.down();
                if down
                    && !held
                    && keys.background()
                    && !area.busy()
                    && tray.is_some()
                    && focused_settings.is_none()
                {
                    let _ = view.evaluate_script("window.beginHold()");
                }
                held = down;
            }
        }
        #[cfg(any(windows, target_os = "macos"))]
        let sync_hover = matches!(
            &event,
            Event::UserEvent(
                Message::Tray(_)
                    | Message::Live(
                        _,
                        scan::live::Event::Start(..)
                            | scan::live::Event::End(..)
                            | scan::live::Event::Released
                    )
                    | Message::Fit(None, ..)
            )
        );
        #[cfg(target_os = "macos")]
        if !window.is_visible()
            || live.as_ref().is_none_or(|session| {
                session.pinned.load(std::sync::atomic::Ordering::SeqCst)
                    || session.peek_until.is_some()
            })
        {
            if let Some(target) = &mut click_target {
                target.hide();
            }
        }
        match event {
            #[cfg(target_os = "macos")]
            Event::WindowEvent {
                window_id, event, ..
            } if click_target
                .as_ref()
                .is_some_and(|target| target.id() == window_id) =>
            {
                use std::sync::atomic::Ordering::SeqCst;
                if let Some(generation) = click_target.as_mut().unwrap().event(event) {
                    if let Some(session) = live.as_ref().filter(|session| {
                        generation == shown && generation == session.generation.load(SeqCst)
                    }) {
                        if !session.pinned.swap(true, SeqCst) {
                            let _ = view.evaluate_script("window.pinScan(true)");
                        }
                    }
                }
            }
            Event::WindowEvent {
                window_id, event, ..
            } if settings_window
                .as_ref()
                .is_some_and(|(_, panel)| panel.id() == window_id) =>
            {
                if matches!(event, WindowEvent::CloseRequested) {
                    if let Some((page, _)) = &settings_window {
                        if page.evaluate_script("window.closeSettings()").is_err() {
                            settings_window = None;
                        }
                    }
                }
            }
            Event::RedrawRequested(id)
                if settings_window
                    .as_ref()
                    .is_some_and(|(_, panel)| panel.id() == id) => {}
            #[cfg(any(windows, target_os = "macos"))]
            Event::UserEvent(Message::Area(event)) => {
                let selected = matches!(event, scan::area::Event::Selected(..));
                if let Err(e) = area.handle(target, &window, event) {
                    eprintln!("Region capture: {e}");
                    area.cancel(&window);
                    window.set_visible(true);
                    let _ = view.evaluate_script(&format!(
                        "statusText.textContent={}",
                        serde_json::json!(e.to_string())
                    ));
                } else if selected && area.selected.is_some() {
                    if let Some(saved) = area.saved.clone() {
                        let _ = commands.send(Action::RememberRegion(saved));
                    }
                    let _ = view.evaluate_script("window.beginHover()");
                }
            }
            #[cfg(any(windows, target_os = "macos"))]
            Event::WindowEvent {
                window_id, event, ..
            } if window_id != window.id() => {
                area.input(&window, window_id, event, activation.clone())
            }
            #[cfg(any(windows, target_os = "macos"))]
            Event::RedrawRequested(id) if id != window.id() => {
                if area.redraw(id).is_err() {
                    area.cancel(&window);
                }
            }
            #[cfg(any(windows, target_os = "macos"))]
            Event::UserEvent(Message::Live(id, action)) => {
                use scan::live::Event as Control;
                if id != 0 && live.as_ref().is_none_or(|s| s.id != id) {
                    return;
                }
                // The worker can see Shift released and pressed again between tray polls.
                if matches!(action, Control::Released) {
                    held = false;
                }
                #[cfg(target_os = "macos")]
                if matches!(
                    action,
                    Control::Released | Control::Capture(..) | Control::Hide | Control::End(_)
                ) {
                    if let Some(target) = &mut click_target {
                        target.hide();
                    }
                }
                match action {
                    #[cfg(target_os = "macos")]
                    Control::Moved(motion) => {
                        use std::sync::atomic::Ordering::SeqCst;
                        if live.as_ref().is_some_and(|session| {
                            session.generation.load(SeqCst) == motion.generation
                                && !session.pinned.load(SeqCst)
                                && session.peek_until.is_none()
                        }) {
                            hover_motion = Some(motion);
                            if window.is_visible() {
                                popup.follow_pointer(&window, motion.point);
                                if let Some(target) = &mut click_target {
                                    if shown == motion.generation {
                                        target.show(motion);
                                    } else {
                                        target.hide();
                                    }
                                }
                            }
                        }
                    }
                    Control::Start(language, keys, automatic) if live.is_none() => {
                        if automatic && (window.is_visible() || area.busy() || !keys.background()) {
                            let _ = view.evaluate_script("window.endScan()");
                            return;
                        }
                        let restore_search = window.is_visible();
                        #[cfg(target_os = "macos")]
                        if let Err(e) = scan::macos::permissions() {
                            window.set_visible(true);
                            let _ = view.evaluate_script(&format!(
                                "window.endScan({},true)",
                                serde_json::json!(e.to_string())
                            ));
                            return;
                        }
                        shown = 0;
                        resized = false;
                        popup.begin_scan(&window);
                        let region = area.selected.take();
                        let excluded = (region.is_some() || keys.refresh)
                            && scan::live::exclude(&window, true);
                        live = Some(scan::live::Session::start(
                            language,
                            keys,
                            automatic,
                            restore_search,
                            region,
                            excluded,
                            commands.clone(),
                            live_proxy.clone(),
                        ));
                    }
                    Control::Start(..) => {}
                    Control::AutoCapture => {
                        if let Some(session) = &mut live {
                            session.auto_capture(&window, settings_window.as_ref().map(|(_, w)| w));
                        }
                    }
                    Control::AutoText(text) => {
                        if let Some(session) = live.as_mut().filter(|session| {
                            session.auto_copy.load(std::sync::atomic::Ordering::SeqCst)
                        }) {
                            session.stable_text.observe(text, |text| {
                                arboard::Clipboard::new()
                                    .and_then(|mut clipboard| clipboard.set_text(text))
                                    .is_ok()
                            });
                        }
                    }
                    Control::Copied(result) => {
                        if shown != 0
                            && live.as_ref().is_some_and(|s| {
                                !s.excluded || s.pinned.load(std::sync::atomic::Ordering::SeqCst)
                            })
                        {
                            scan::live::visible(&window, true);
                        }
                        let result = result.and_then(|text| {
                            if text.is_empty() {
                                Err("No text found.".to_string())
                            } else {
                                arboard::Clipboard::new()
                                    .and_then(|mut c| c.set_text(text))
                                    .map_err(|e| e.to_string())
                            }
                        });
                        if let Err(error) = result {
                            let _ =
                                live_proxy.send_event(Message::Live(id, Control::End(Some(error))));
                        }
                    }
                    Control::Capture(ticket, screen, regional, worker) => {
                        if let Some(session) = live.as_mut().filter(|s| {
                            s.generation.load(std::sync::atomic::Ordering::SeqCst) == ticket
                        }) {
                            if session.peek_until.take().is_some() && session.excluded {
                                scan::live::exclude(&window, true);
                            }
                            // Serialize hiding with frame requests, including rapid re-presses and display changes.
                            shown = 0;
                            scan::live::visible(&window, false);
                            if worker
                                .send(scan::live::Request::Lookup(ticket, screen, regional, None))
                                .is_err()
                            {
                                let _ = live_proxy.send_event(Message::Live(
                                    id,
                                    Control::End(Some("Screen unavailable.".into())),
                                ));
                            }
                        }
                    }
                    Control::Hide => {
                        shown = 0;
                        scan::live::visible(&window, false);
                    }
                    Control::Pin { focus } => {
                        if let Some(session) = &live {
                            use std::sync::atomic::Ordering::SeqCst;
                            if shown != 0 && shown == session.generation.load(SeqCst) {
                                #[cfg(windows)]
                                popup.remember_source_focus(&window);
                                let _ = view.evaluate_script(&format!("window.pinScan({focus})"));
                            } else {
                                session.pinned.store(false, SeqCst);
                            }
                        }
                    }
                    #[cfg(windows)]
                    Control::Scroll(key) => {
                        if shown != 0
                            && live
                                .as_ref()
                                .is_some_and(|s| s.pinned.load(std::sync::atomic::Ordering::SeqCst))
                        {
                            let _ = view.evaluate_script(&format!("window.scrollScan({key})"));
                        }
                    }
                    Control::Unpin => {
                        let _ = view.evaluate_script("window.unpinScan()");
                    }
                    Control::Released if shown != 0 => {
                        if let Some(session) = &mut live {
                            if session.excluded {
                                scan::live::exclude(&window, false);
                            }
                            session.peek_until =
                                Some(std::time::Instant::now() + scan::live::PEEK_DELAY);
                        }
                    }
                    end @ (Control::End(_) | Control::Released) => {
                        let error = if let Control::End(error) = end {
                            error
                        } else {
                            None
                        };
                        if let Some(reason) = &error {
                            eprintln!("Scan stopped: {reason}");
                        }
                        let restore = live.take().is_some_and(|s| s.restore_search);
                        shown = 0;
                        let restore_search = restore || error.is_some();
                        #[cfg(windows)]
                        if !restore_search {
                            popup.restore_source_focus(&window);
                        }
                        popup.end_scan(&window);
                        if restore_search {
                            window.set_visible(true);
                        }
                        let _ = view.evaluate_script(&format!(
                            "window.endScan({},{restore_search})",
                            serde_json::json!(error)
                        ));
                    }
                }
            }
            #[cfg(target_os = "macos")]
            Event::Reopen { .. } if tray.is_some() => {
                let _ = activation.send_event(Message::Tray("search".into()));
            }
            #[cfg(any(windows, target_os = "macos"))]
            Event::UserEvent(Message::Selected(id, text, notice)) => {
                if selection.generation == id && !window.is_focused() {
                    let _ = activation.send_event(Message::Activate(
                        instance::Launch { text, scan: false },
                        notice,
                    ));
                }
            }
            #[cfg(any(windows, target_os = "macos"))]
            Event::UserEvent(Message::Shortcut(id)) => {
                if let Some((page, _)) = focused_settings {
                    if let Some(chord) = shortcuts.chord(id) {
                        let chord = serde_json::json!(chord);
                        let _ = page
                            .evaluate_script(&format!("window.recordRegisteredShortcut({chord})"));
                    }
                    return;
                }
                if let Some(action) = shortcuts.command(id) {
                    if let Some(id) = action.strip_prefix("select:") {
                        indicator.pending = Some(id.to_owned());
                    }
                    if action == "search"
                        && shown != 0
                        && live.as_ref().is_some_and(|s| {
                            s.pinned.load(std::sync::atomic::Ordering::SeqCst)
                                && (window.is_focused() || popup_window::contains_cursor(&window))
                        })
                    {
                        let _ = view.evaluate_script("window.toggleSearch()");
                    } else if action == "search" && !window.is_focused() {
                        selection.start(&window, activation.clone());
                        #[cfg(windows)]
                        if live.is_none() && !window.is_visible() && !area.busy() {
                            if let Some(icon) = &tray {
                                icon.place(&window, corner_size);
                            }
                            let _ = view.evaluate_script("window.activateSearch('',true)");
                            // Copy-only apps need to retain focus until selection capture finishes.
                            scan::live::visible(&window, true);
                        }
                    } else if action == "search" && live.is_none() && window.is_visible() {
                        let _ = view.evaluate_script("window.toggleSearch()");
                    } else if let Some(session) = live.as_ref().filter(|_| action == "scan") {
                        let _ = activation
                            .send_event(Message::Live(session.id, scan::live::Event::End(None)));
                    } else {
                        let _ = activation.send_event(Message::Tray(action));
                    }
                }
            }
            #[cfg(any(windows, target_os = "macos"))]
            Event::UserEvent(Message::Bind(owner, bindings)) => match shortcuts.apply(&bindings) {
                Ok(()) => {
                    let _ = commands.send(Action::Shortcuts { owner, bindings });
                }
                Err(error) => {
                    let _ = activation.send_event(Message::Result(
                        serde_json::json!({"version":1,"type":"shortcuts","error":error}),
                    ));
                }
            },
            #[cfg(any(windows, target_os = "macos"))]
            Event::UserEvent(Message::Tray(action)) => {
                if action != "grab" {
                    area.cancel(&window);
                }
                selection.generation += 1;
                #[cfg(windows)]
                if matches!(action.as_str(), "quit" | "hide")
                    && live.is_none()
                    && popup.is_search()
                    && window.is_visible()
                {
                    let actual = window.inner_size().to_logical::<u32>(window.scale_factor());
                    let size = [actual.width, actual.height];
                    if size != corner_size
                        && actual.width >= minimum_search_width
                        && actual.height >= 190
                    {
                        corner_size = size;
                        let _ = commands.send(Action::RememberSize(size));
                    }
                }
                match action.as_str() {
                    id if id.starts_with("select:") => {
                        let id = serde_json::json!(&id[7..]);
                        if let Some(old) = live.take() {
                            area.selected = old.region;
                            shown = 0;
                            popup.end_scan(&window);
                        }
                        let _ = view.evaluate_script(&format!("window.switchProfile({id})"));
                    }
                    "quit" => {
                        let _ = commands.send(Action::Close);
                    }
                    "hide" if tray.is_none() => {
                        let _ = commands.send(Action::Close);
                    }
                    "hide" => {
                        let _ = view.evaluate_script("window.stopPlayback()");
                        if let Some(session) = &mut live {
                            session.restore_search = false;
                            let _ = activation.send_event(Message::Live(
                                session.id,
                                scan::live::Event::End(None),
                            ));
                        } else {
                            scan::live::visible(&window, false);
                            window.set_visible(false);
                        }
                    }
                    "copyHover" => {
                        if let Some(session) = &live {
                            session.copy_area(&window);
                        }
                    }
                    "hover" if live.as_ref().is_some_and(|s| s.region.is_some()) => {
                        if let Some(session) = &live {
                            let _ = activation.send_event(Message::Live(
                                session.id,
                                scan::live::Event::End(None),
                            ));
                        }
                    }
                    "grab" | "hover" | "area" => {
                        if live.take().is_some() {
                            shown = 0;
                            popup.end_scan(&window);
                            let _ = view.evaluate_script("window.endScan()");
                        }
                        if action == "hover" && area.restore(&window) {
                            let _ = view.evaluate_script("window.beginHover()");
                            return;
                        }
                        if let Err(e) = area.start(
                            &window,
                            provider.clone(),
                            action != "grab",
                            activation.clone(),
                        ) {
                            window.set_visible(true);
                            let _ = view.evaluate_script(&format!(
                                "statusText.textContent={}",
                                serde_json::json!(e.to_string())
                            ));
                        }
                    }
                    "search" | "scan" => {
                        let request = instance::Launch {
                            text: String::new(),
                            scan: action == "scan",
                        };
                        let _ = activation.send_event(Message::Activate(request, None));
                    }
                    "more" => {
                        let _ = activation.send_event(Message::Settings(true));
                    }
                    _ => {}
                }
            }
            Event::UserEvent(Message::Activate(request, notice)) => {
                #[cfg(any(windows, target_os = "macos"))]
                area.cancel(&window);
                #[cfg(any(windows, target_os = "macos"))]
                {
                    selection.generation += 1;
                }
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(session) = &live {
                    if !request.scan {
                        let _ = live_proxy
                            .send_event(Message::Live(session.id, scan::live::Event::End(None)));
                        let _ = live_proxy.send_event(Message::Activate(request, notice));
                    }
                    return;
                }
                if request.scan {
                    let _ = view.evaluate_script("document.getElementById('scan').click()");
                } else {
                    #[cfg(any(windows, target_os = "macos"))]
                    if let Some(icon) = &tray {
                        if !window.is_visible() {
                            icon.place(&window, corner_size);
                        }
                    }
                    window.set_minimized(false);
                    window.set_visible(true);
                    window.set_focus();
                    let _ = view.evaluate_script(&format!(
                        "window.activateSearch({}, false, {})",
                        serde_json::json!(request.text),
                        serde_json::json!(notice)
                    ));
                }
            }
            Event::UserEvent(Message::PickBundle(export)) => {
                #[cfg(any(windows, target_os = "macos"))]
                {
                    let picker = rfd::FileDialog::new().add_filter("Wordcel resources", &["zip"]);
                    let file = if export {
                        picker.set_file_name("wordcel-resources.zip").save_file()
                    } else {
                        picker.pick_file()
                    };
                    if let Some(path) = file {
                        let _ = commands.send(Action::BundleFile { path, export });
                    }
                }
            }
            Event::UserEvent(Message::PickAudio) => {
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Audio database", &["db", "sqlite3", "sqlite"])
                    .pick_file()
                {
                    let _ = commands.send(Action::AudioFile(path));
                }
            }
            Event::UserEvent(Message::PickArchives(owner)) => {
                #[cfg(any(windows, target_os = "macos"))]
                {
                    let paths = rfd::FileDialog::new()
                        .add_filter("Yomitan", &["zip"])
                        .set_title("Import dictionary ZIPs")
                        .pick_files();
                    if let Some(paths) = paths {
                        let _ = commands.send(Action::Archives {
                            owner: Some(owner),
                            paths,
                        });
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                #[cfg(any(windows, target_os = "macos"))]
                if tray.is_some() {
                    let _ = activation.send_event(Message::Tray("hide".into()));
                    return;
                }
                let _ = commands.send(Action::Close);
            }
            #[cfg(any(windows, target_os = "macos"))]
            Event::UserEvent(Message::Blur) => {
                #[cfg(target_os = "macos")]
                if resize.is_some() {
                    return;
                }
                if tray.is_some()
                    && window.is_visible()
                    && live.is_none()
                    && !area.busy()
                    && !window.is_focused()
                    && popup.is_search()
                    && !scan::live::snipping()
                    && !popup_window::contains_cursor(&window)
                {
                    let _ = view.evaluate_script("window.dismissInactive()");
                }
            }
            #[cfg(windows)]
            Event::WindowEvent {
                event: WindowEvent::Resized(size),
                ..
            } if shape_size != Some(size) => {
                shape_size = Some(size);
                popup_window::shape(&window, true);
            }
            Event::UserEvent(Message::Resize(direction)) => {
                #[cfg(any(windows, target_os = "macos"))]
                {
                    resized = live.is_some();
                }
                #[cfg(target_os = "macos")]
                {
                    if let Some(session) = &live {
                        if !session
                            .pinned
                            .swap(true, std::sync::atomic::Ordering::SeqCst)
                        {
                            let _ = view.evaluate_script("window.pinScan(true)");
                        }
                    }
                    let minimum_height = if live.is_some() { 72 } else { 190 };
                    resize = Some(scan::macos::PopupResize::new(
                        &window,
                        direction,
                        minimum_height,
                    ));
                    popup.clear_preview_geometry();
                    *control = ControlFlow::WaitUntil(std::time::Instant::now());
                }
                #[cfg(not(target_os = "macos"))]
                let _ = window.drag_resize_window(direction);
            }
            Event::UserEvent(Message::Settings(open)) => {
                if !open {
                    settings_window = None;
                } else if let Some((_, panel)) = &settings_window {
                    panel.set_minimized(false);
                    panel.set_focus();
                } else {
                    let mut create = || -> Result<_, Box<dyn std::error::Error>> {
                        let panel = WindowBuilder::new()
                            .with_title("Wordcel Settings")
                            .with_inner_size(LogicalSize::new(
                                if cfg!(target_os = "macos") { 680 } else { 800 },
                                if cfg!(target_os = "macos") { 500 } else { 560 },
                            ))
                            .with_visible(false)
                            .build(target)?;
                        let page = build_view(
                            &panel,
                            &mut settings_context,
                            activation.clone(),
                            commands.clone(),
                            writable,
                            enable_tray,
                            false,
                            true,
                        )?;
                        Ok((page, panel))
                    };
                    match create() {
                        Ok(panel) => settings_window = Some(panel),
                        Err(error) => eprintln!("Settings: {error}"),
                    }
                }
            }
            Event::UserEvent(Message::Close) => *control = ControlFlow::Exit,
            Event::UserEvent(Message::Pin { pinned, focus }) => {
                #[cfg(not(any(windows, target_os = "macos")))]
                let _ = focus;
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(session) = &live {
                    session
                        .pinned
                        .store(pinned, std::sync::atomic::Ordering::SeqCst);
                    if pinned {
                        #[cfg(windows)]
                        popup.remember_source_focus(&window);
                        if !window.is_visible() {
                            scan::live::visible(&window, true);
                        }
                        #[cfg(windows)]
                        scan::live::focusable(&window, true);
                        #[cfg(target_os = "macos")]
                        window.set_focusable(true);
                        if focus {
                            #[cfg(windows)]
                            if !window.is_focused() {
                                scan::live::focus_overlay(&window);
                                let _ = view.focus();
                            }
                            #[cfg(target_os = "macos")]
                            {
                                window.set_focus();
                                let _ = view.focus();
                            }
                        }
                    }
                    if !pinned {
                        #[cfg(windows)]
                        popup.restore_source_focus(&window);
                        session
                            .generation
                            .store(0, std::sync::atomic::Ordering::SeqCst);
                        shown = 0;
                        scan::live::visible(&window, false);
                        // Restore capture exclusion while hidden so pinning never
                        // changes the compositor mode of the visible preview.
                        if session.excluded {
                            scan::live::exclude(&window, true);
                        }
                        #[cfg(windows)]
                        {
                            scan::live::focusable(&window, false);
                        }
                    }
                    return;
                }
                #[cfg(not(any(windows, target_os = "macos")))]
                window.set_always_on_top(pinned);
            }
            Event::UserEvent(Message::Fit(height, anchor, generation)) => {
                #[cfg(target_os = "macos")]
                if height.is_some() && resize.is_some() {
                    return;
                }
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(session) = &live {
                    if height.is_none() {
                        live = None;
                        shown = 0;
                        popup.end_scan(&window);
                        window.set_visible(true);
                        window.set_focus();
                        return;
                    }
                    let current = session.generation.load(std::sync::atomic::Ordering::SeqCst);
                    if generation != Some(current) || current == 0 {
                        return;
                    }
                    let reveal = !window.is_visible();
                    shown = current;
                    #[cfg(target_os = "macos")]
                    let motion = hover_motion.filter(|motion| {
                        motion.generation == current
                            && session.peek_until.is_none()
                            && !session.pinned.load(std::sync::atomic::Ordering::SeqCst)
                    });
                    #[cfg(target_os = "macos")]
                    let anchor = anchor.map(|anchor| match motion {
                        Some(motion) => anchor.with_pointer(motion.point),
                        None => anchor,
                    });
                    popup.fit(&window, height, anchor);
                    if reveal {
                        scan::live::visible(&window, true);
                    }
                    #[cfg(target_os = "macos")]
                    if let Some((target, motion)) = click_target.as_mut().zip(motion) {
                        target.show(motion);
                    }
                    #[cfg(windows)]
                    session.watch_click(shown, &live_proxy);
                    return;
                }
                if generation.unwrap_or(0) == 0 {
                    popup.fit(&window, height, anchor)
                }
            }
            Event::UserEvent(Message::Result(data)) => {
                if matches!(data["type"].as_str(), Some("import" | "bundle" | "setup")) {
                    if data["busy"] == true {
                        transfers = Some(data.clone());
                    } else if transfers
                        .as_ref()
                        .is_some_and(|job| job["type"] == data["type"])
                    {
                        transfers = None;
                    }
                }
                if data["type"] == "sample" {
                    if let Some((page, _)) = &settings_window {
                        let _ = page.evaluate_script(&format!("window.receive({data})"));
                    }
                    return;
                }
                if data["settingsOnly"] == true {
                    if let Some((page, panel)) = &settings_window {
                        let _ = page.evaluate_script(&format!("window.receive({data})"));
                        if let Some(job) = &transfers {
                            let _ = page.evaluate_script(&format!("window.receive({job})"));
                        }
                        panel.set_visible(true);
                        panel.set_focus();
                    }
                    return;
                }
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(generation) = data["generation"].as_u64().filter(|n| *n != 0) {
                    if live.as_ref().is_none_or(|s| {
                        s.peek_until.is_some()
                            || s.generation.load(std::sync::atomic::Ordering::SeqCst) != generation
                    }) {
                        return;
                    }
                    if let Some(error) = data["error"].as_str() {
                        if let Some(session) = &live {
                            let _ = live_proxy.send_event(Message::Live(
                                session.id,
                                scan::live::Event::End(Some(error.into())),
                            ));
                        }
                        return;
                    }
                    shown = 0;
                    #[cfg(target_os = "macos")]
                    if let Some(target) = &mut click_target {
                        target.hide();
                    }
                    if data["miss"] == true {
                        scan::live::visible(&window, false);
                        return;
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(preload) = data["preload"].as_bool() {
                    preload_ocr = preload;
                    if enable_tray && preload && data["type"] == "startup" {
                        provider.preload();
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(id) = data["language"]
                    .as_str()
                    .filter(|_| data["profiles"].is_object())
                {
                    if data["type"] == "profile"
                        && indicator.pending.take().as_deref() == Some(id)
                        && data["error"].is_null()
                    {
                        let name = data["profiles"][id]["name"]
                            .as_str()
                            .map(String::from)
                            .unwrap_or_else(|| id.to_uppercase());
                        if let Err(e) = indicator.show(&name) {
                            eprintln!("Profile: {e}")
                        }
                        indicator.tick(control);
                    }
                    selection.generation += 1;
                    if enable_tray && data.get("scanKeys").is_some() {
                        let keys = serde_json::from_value::<scan::live::Keys>(
                            data["scanKeys"][id].clone(),
                        )
                        .ok()
                        .filter(|v| v.valid())
                        .unwrap_or_default();
                        held = keys.down();
                        trigger = (!keys.manual_only).then_some(keys);
                    }
                    let prefs = &data["profiles"][id]["display"];
                    cursor_margin = (prefs["closeOnCursorLeave"] == true).then(|| {
                        prefs["cursorCloseMargin"]
                            .as_f64()
                            .unwrap_or(60.)
                            .clamp(0., 300.)
                    });
                    let old = provider.clone();
                    provider.paddle = data["profiles"][id]["paddle"] == true;
                    provider.language = data["profiles"][id]["language"]
                        .as_str()
                        .unwrap_or(id)
                        .to_string();
                    if enable_tray && preload_ocr && (provider != old || data["type"] == "init") {
                        provider.preload();
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                if data["type"] == "keys" && data["error"].is_null() {
                    if let Ok(keys) =
                        serde_json::from_value::<scan::live::Keys>(data["keys"].clone())
                    {
                        if let Some(session) = &mut live {
                            if session
                                .auto_copy
                                .swap(keys.auto_copy, std::sync::atomic::Ordering::SeqCst)
                                != keys.auto_copy
                            {
                                session.stable_text = Default::default();
                            }
                        }
                        if enable_tray {
                            held = keys.down();
                            trigger = (!keys.manual_only).then_some(keys);
                        }
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                let mut data = if data.get("shortcuts").is_some() {
                    let mut data = data;
                    if data["type"] == "init" {
                        area.saved = serde_json::from_value(data["hoverRegion"].take()).ok();
                        if data["startHover"] == true && area.restore(&window) {
                            data["startScan"] = true.into();
                        }
                    }
                    if enable_tray {
                        if let Err(error) = shortcuts.restore(&data) {
                            data["shortcutError"] = error.into();
                        }
                    }
                    data
                } else {
                    data
                };
                #[cfg(any(windows, target_os = "macos"))]
                if data["type"] == "init" && enable_tray {
                    #[cfg(target_os = "macos")]
                    if let Ok(width) = serde_json::from_value::<u32>(data["hoverWidth"].clone()) {
                        popup.set_hover_width(width);
                    }
                    match tray::build(activation.clone()) {
                        Ok(icon) => {
                            if let Ok([w, h]) =
                                serde_json::from_value::<[u32; 2]>(data["cornerSize"].clone())
                            {
                                corner_size = [w.max(minimum_search_width), h.max(190)];
                            }
                            let open_search = !cfg!(target_os = "macos")
                                || data["quickSetup"] == true
                                || data["importing"] == true
                                || data["initial"]
                                    .as_str()
                                    .is_some_and(|text| !text.is_empty());
                            if initial_search && open_search && data["startScan"] != true {
                                icon.place(&window, corner_size);
                                window.set_visible(true);
                                window.set_focus();
                            }
                            data["tray"] = true.into();
                            tray = Some(icon);
                        }
                        Err(error) => {
                            eprintln!("Tray: {error}");
                            if background || initial_search {
                                window.set_visible(true);
                            }
                        }
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(icon) = &mut tray {
                    if let Err(e) = icon.update(&data) {
                        eprintln!("Tray profiles: {e}");
                    }
                }
                if data["type"] == "init" {
                    if let Some(server) = owner.take() {
                        let proxy = activation.clone();
                        std::thread::spawn(move || loop {
                            if let Ok(request) = server.next() {
                                if proxy.send_event(Message::Activate(request, None)).is_err() {
                                    break;
                                }
                            }
                        });
                    }
                }
                if let Some((page, _)) = &settings_window {
                    if !matches!(
                        data["type"].as_str(),
                        Some("init" | "result" | "scan" | "clip" | "audioChoices")
                    ) {
                        let _ = page.evaluate_script(&format!("window.receive({data})"));
                    }
                }
                if let Err(error) = view.evaluate_script(&format!("window.receive({data})")) {
                    eprintln!("Web view: {error}");
                    *control = ControlFlow::Exit;
                }
            }
            _ => {}
        }
        #[cfg(any(windows, target_os = "macos"))]
        if sync_hover {
            if let Some(icon) = &tray {
                icon.hover(live.as_ref().is_some_and(|s| s.region.is_some()));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bundled_assets_and_named_commands() {
        assert_eq!(asset("/popup.js").status(), 200);
        assert_eq!(asset("/../Cargo.toml").status(), 404);
        assert!(
            serde_json::from_str::<Action>(r#"{"action":"open","url":"https://example.org"}"#)
                .is_err()
        );
        assert!(serde_json::from_str::<Action>(r#"{"action":"pin","pinned":"yes"}"#).is_err());
    }
}
