#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod desktop;
mod instance;
mod placement;
mod popup_window;
#[cfg(any(windows, target_os = "macos"))]
mod scan;
#[cfg(any(windows, target_os = "macos"))]
mod tray;

use popup_window::{HoverAnchor, PopupWindow};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::io::{self, BufRead, Write};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{http::Response, NewWindowResponse, WebContext, WebViewBuilder};

const HOME: &str = "wordcel://localhost/";
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'";

fn asset(path: &str) -> Response<Cow<'static, [u8]>> {
    let (mime, data): (&str, &[u8]) = match path {
        "/" => (
            "text/html; charset=utf-8",
            include_bytes!("../ui/index.html"),
        ),
        "/history.js" => ("application/javascript", include_bytes!("../ui/history.js")),
        "/popup.js" => ("application/javascript", include_bytes!("../ui/popup.js")),
        "/layouts.js" => ("application/javascript", include_bytes!("../ui/layouts.js")),
        "/popup.css" => ("text/css", include_bytes!("../ui/popup.css")),
        "/sans.ttf" => (
            "font/ttf",
            include_bytes!("../../../src/wordcel/resources/fonts/NotoSans.ttf"),
        ),
        "/italic.ttf" => (
            "font/ttf",
            include_bytes!("../../../src/wordcel/resources/fonts/NotoSans-Italic.ttf"),
        ),
        "/japanese.ttf" => (
            "font/ttf",
            include_bytes!("../../../src/wordcel/resources/fonts/NotoSansJP.ttf"),
        ),
        "/arabic.ttf" => (
            "font/ttf",
            include_bytes!("../../../src/wordcel/resources/fonts/NotoNaskhArabic.ttf"),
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
        .header("Content-Security-Policy", CSP)
        .header("X-Content-Type-Options", "nosniff")
        .body(Cow::Borrowed(data))
        .unwrap()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    html: String,
    css: String,
    #[serde(default)]
    dictionaries: std::collections::BTreeMap<String, DictionaryStyle>,
    #[serde(default)]
    hide_labels: bool,
    #[serde(default)]
    hide_examples: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DictionaryStyle {
    css: String,
    hide_labels: Option<bool>,
    hide_examples: Option<bool>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Action {
    #[cfg(any(windows, target_os = "macos"))]
    ScanKeys {
        language: String,
        keys: scan::live::Keys,
    },
    #[cfg(any(windows, target_os = "macos"))]
    Scan {
        language: String,
    },
    #[cfg(any(windows, target_os = "macos"))]
    #[serde(skip)]
    Scanned(std::result::Result<scan::Selection, String>),
    Import,
    Replace {
        id: String,
    },
    CancelJob,
    Remove {
        id: String,
    },
    #[serde(skip)]
    Refresh(std::sync::mpsc::Sender<bool>),
    Preferences {
        order: Vec<String>,
        disabled: Vec<String>,
    },
    #[serde(skip)]
    Archives {
        paths: Vec<std::path::PathBuf>,
        id: Option<String>,
    },
    #[serde(skip)]
    JobDone(Option<String>),
    Startup {
        id: String,
    },
    Profile {
        id: String,
        source: String,
        selection: bool,
        #[serde(default)]
        display: desktop::DisplayPrefs,
        operation: String,
        name: String,
        target: String,
    },
    HistorySettings {
        settings: desktop::history::Settings,
    },
    Record {
        token: u64,
        mode: String,
    },
    Browse {
        revision: u64,
        text: String,
        language: String,
        offset: usize,
    },
    ClearHistory,
    Forget {
        id: i64,
    },
    Ready,
    Painted {
        id: u64,
        elapsed: f64,
        #[serde(default)]
        layout: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        probe: Option<Value>,
    },
    Lookup {
        id: u64,
        text: String,
        language: String,
        preview: bool,
        offset: usize,
        #[serde(default)]
        vertical: bool,
        source: Option<[i32; 4]>,
    },
    Preset {
        language: String,
        name: String,
        layout: Option<Layout>,
    },
    Pin {
        pinned: bool,
    },
    Fit {
        generation: Option<u64>,
        height: Option<u32>,
        anchor: Option<HoverAnchor>,
    },
    Close,
}

enum Message {
    Activate(instance::Launch),
    #[cfg(any(windows, target_os = "macos"))]
    Tray(String),
    #[cfg(any(windows, target_os = "macos"))]
    Live(u64, scan::live::Event),
    PickArchives(Option<String>),
    Result(Value),
    Pin(bool),
    Fit(Option<u32>, Option<HoverAnchor>, Option<u64>),
    Close,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--licenses")) {
        print!(
            "{}",
            concat!(
                include_str!("../../../src/wordcel/resources/licenses/GPL-3.0.txt"),
                "\n",
                include_str!("../../../src/wordcel/resources/licenses/noto-sans.txt"),
                "\n",
                include_str!("../../../src/wordcel/resources/licenses/noto-sans-jp.txt"),
                "\n",
                include_str!("../../../src/wordcel/resources/licenses/noto-naskh-arabic.txt"),
                "\n",
                include_str!("../../../src/wordcel/resources/licenses/romkan2.txt"),
                "\n",
                include_str!("../../../src/wordcel/resources/licenses/turkish-analysis.txt"),
                "\n",
                include_str!("../../../src/wordcel/resources/licenses/zeyrek.txt")
            )
        );
        return Ok(());
    }
    let options = desktop::Options::parse()?;
    let owner = if options.bridge {
        None
    } else {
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
        Some(owner)
    };
    let event_loop = EventLoopBuilder::<Message>::with_user_event().build();
    let background = options.background;
    let hover = options.hover || options.scan || background;
    #[cfg(any(windows, target_os = "macos"))]
    let enable_tray = !options.bridge && options.report.is_none() && !options.exit_on_close;
    let window = WindowBuilder::new()
        .with_visible(!options.scan && !background)
        .with_title(if options.bridge {
            "Wordcel · Search"
        } else {
            "Wordcel Rust Dev · Search"
        })
        .with_focused(!hover)
        .with_inner_size(LogicalSize::new(480, 360))
        .build(&event_loop)?;
    let input = event_loop.create_proxy();
    let actions = event_loop.create_proxy();
    let mut context = WebContext::new(Some(options.web_data()));
    let (sender, inbox) = std::sync::mpsc::channel();
    let bridge = options.bridge;
    let writable = options.writable;
    let commands = sender.clone();
    let worker = sender.clone();
    let view = WebViewBuilder::new_with_web_context(&mut context)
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
                Action::Fit {
                    height,
                    anchor,
                    generation,
                } => {
                    let _ = actions.send_event(Message::Fit(height, anchor, generation));
                }
                Action::Pin { pinned } => {
                    let _ = actions.send_event(Message::Pin(pinned));
                }
                Action::Import if writable => {
                    let _ = actions.send_event(Message::PickArchives(None));
                }
                Action::Replace { id } if writable => {
                    let _ = actions.send_event(Message::PickArchives(Some(id)));
                }
                #[cfg(any(windows, target_os = "macos"))]
                Action::Close if enable_tray => {
                    let _ = actions.send_event(Message::Tray("hide".into()));
                }
                Action::Close if bridge => {
                    let _ = actions.send_event(Message::Close);
                }
                _ if !bridge => {
                    let _ = sender.send(action);
                }
                _ => {
                    if writeln!(
                        io::stdout().lock(),
                        "{}",
                        serde_json::to_string(&action).unwrap()
                    )
                    .is_err()
                    {
                        let _ = actions.send_event(Message::Close);
                    }
                }
            }
        })
        .with_url(HOME)
        .build(&window)?;
    std::thread::spawn(move || {
        if !bridge {
            if let Err(e) = desktop::serve(options, inbox, worker, input.clone()) {
                eprintln!("Wordcel startup: {e}");
                let _ = input.send_event(Message::Close);
            }
            return;
        }
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            match serde_json::from_str::<Value>(&line) {
                Ok(data) if data["version"] == 1 => {
                    if input.send_event(Message::Result(data)).is_err() {
                        return;
                    }
                }
                _ => break,
            }
        }
        let _ = input.send_event(Message::Close);
    });
    let mut owner = owner;
    let activation = event_loop.create_proxy();
    #[cfg(any(windows, target_os = "macos"))]
    let mut tray: Option<tray_icon::TrayIcon> = None;
    let mut popup = PopupWindow::default();
    #[cfg(target_os = "macos")]
    let mut saved_behavior = None;
    #[cfg(any(windows, target_os = "macos"))]
    let live_proxy = event_loop.create_proxy();
    #[cfg(any(windows, target_os = "macos"))]
    let mut live: Option<scan::live::Session> = None;
    #[cfg(any(windows, target_os = "macos"))]
    let mut shown = 0;
    event_loop.run(move |event, _, control| {
        *control = ControlFlow::Wait;
        match event {
            #[cfg(any(windows, target_os = "macos"))]
            Event::UserEvent(Message::Live(id, action)) => {
                use scan::live::Event as Control;
                if id != 0 && live.as_ref().is_none_or(|s| s.id != id) {
                    return;
                }
                match action {
                    Control::Start(language, keys) if live.is_none() => {
                        #[cfg(target_os = "macos")]
                        if let Err(e) = scan::macos::permissions() {
                            window.set_visible(true);
                            let _ = view.evaluate_script(&format!(
                                "window.endScan({})",
                                serde_json::json!(e.to_string())
                            ));
                            return;
                        }
                        shown = 0;
                        window.set_visible(false);
                        window.set_focusable(false);
                        window.set_decorations(false);
                        #[cfg(target_os = "macos")]
                        {
                            saved_behavior = Some(scan::macos::configure(&window));
                        }
                        window.set_always_on_top(true);
                        live = Some(scan::live::Session::start(
                            language,
                            keys,
                            commands.clone(),
                            live_proxy.clone(),
                        ));
                    }
                    Control::Start(..) => {}
                    Control::Capture(ticket, screen, worker) => {
                        if live.as_ref().is_some_and(|s| {
                            s.generation.load(std::sync::atomic::Ordering::SeqCst) == ticket
                        }) {
                            // Serialize hiding with frame requests, including rapid re-presses and display changes.
                            shown = 0;
                            scan::live::visible(&window, false);
                            if worker.send((ticket, screen)).is_err() {
                                let _ = live_proxy.send_event(Message::Live(
                                    id,
                                    Control::End(Some("Screen unavailable.".into())),
                                ));
                            }
                        }
                    }
                    Control::Hide => {
                        let _ = view.evaluate_script("visits.reset()");
                        shown = 0;
                        scan::live::visible(&window, false);
                    }
                    Control::Pin => {
                        if let Some(session) = &live {
                            use std::sync::atomic::Ordering::SeqCst;
                            if shown != 0 && shown == session.generation.load(SeqCst) {
                                let _ = view.evaluate_script("window.pinScan()");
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
                    Control::End(error) => {
                        live = None;
                        shown = 0;
                        scan::live::visible(&window, false);
                        window.set_always_on_top(false);
                        #[cfg(target_os = "macos")]
                        if let Some(behavior) = saved_behavior.take() {
                            scan::macos::restore(&window, behavior);
                        }
                        window.set_decorations(true);
                        window.set_focusable(true);
                        popup.fit(&window, None, None);
                        let _ = view.evaluate_script(&format!(
                            "window.endScan({})",
                            serde_json::json!(error)
                        ));
                        window.set_visible(true);
                    }
                }
            }
            #[cfg(target_os = "macos")]
            Event::Reopen { .. } if tray.is_some() => {
                let _ = activation.send_event(Message::Tray("search".into()));
            }
            #[cfg(any(windows, target_os = "macos"))]
            Event::UserEvent(Message::Tray(action)) => match action.as_str() {
                "quit" => {
                    let _ = commands.send(Action::Close);
                }
                "hide" if tray.is_none() => {
                    let _ = commands.send(Action::Close);
                }
                "hide" => {
                    if let Some(session) = &live {
                        let _ = activation
                            .send_event(Message::Live(session.id, scan::live::Event::End(None)));
                    } else {
                        window.set_visible(false);
                    }
                }
                "search" | "scan" => {
                    let request = instance::Launch {
                        text: String::new(),
                        scan: action == "scan",
                    };
                    let _ = activation.send_event(Message::Activate(request));
                }
                "visits" | "profile" => {
                    if let Some(session) = &live {
                        let _ = activation
                            .send_event(Message::Live(session.id, scan::live::Event::End(None)));
                        let _ = activation.send_event(Message::Tray(action));
                    } else {
                        window.set_minimized(false);
                        window.set_visible(true);
                        window.set_focus();
                        let _ = view.evaluate_script(&format!("window.openPanel('{action}')"));
                    }
                }
                _ => {}
            },
            Event::UserEvent(Message::Activate(request)) => {
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(session) = &live {
                    if !request.scan {
                        let _ = live_proxy
                            .send_event(Message::Live(session.id, scan::live::Event::End(None)));
                        let _ = live_proxy.send_event(Message::Activate(request));
                    }
                    return;
                }
                if request.scan {
                    let _ = view.evaluate_script("document.getElementById('scan').click()");
                } else {
                    window.set_minimized(false);
                    window.set_visible(true);
                    window.set_focus();
                    let _ = view.evaluate_script(&format!(
                        "window.activateSearch({})",
                        serde_json::json!(request.text)
                    ));
                }
            }
            Event::UserEvent(Message::PickArchives(id)) => {
                #[cfg(any(windows, target_os = "macos"))]
                {
                    let dialog = rfd::FileDialog::new().add_filter("Yomitan", &["zip"]);
                    let paths = if id.is_some() {
                        dialog
                            .set_title("Replace dictionary")
                            .pick_file()
                            .map(|p| vec![p])
                    } else {
                        dialog.set_title("Import dictionaries").pick_files()
                    };
                    if let Some(paths) = paths {
                        let _ = commands.send(Action::Archives { paths, id });
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } if !bridge => {
                #[cfg(any(windows, target_os = "macos"))]
                if tray.is_some() {
                    let _ = activation.send_event(Message::Tray("hide".into()));
                    return;
                }
                let _ = commands.send(Action::Close);
            }
            Event::UserEvent(Message::Close)
            | Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *control = ControlFlow::Exit,
            Event::UserEvent(Message::Pin(pinned)) => {
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(session) = &live {
                    session
                        .pinned
                        .store(pinned, std::sync::atomic::Ordering::SeqCst);
                    if !pinned {
                        session
                            .generation
                            .store(0, std::sync::atomic::Ordering::SeqCst);
                        shown = 0;
                        scan::live::visible(&window, false);
                    }
                    return;
                }
                window.set_always_on_top(pinned)
            }
            Event::UserEvent(Message::Fit(height, anchor, generation)) => {
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(session) = &live {
                    if height.is_none() {
                        live = None;
                        shown = 0;
                        scan::live::visible(&window, false);
                        window.set_always_on_top(false);
                        #[cfg(target_os = "macos")]
                        if let Some(behavior) = saved_behavior.take() {
                            scan::macos::restore(&window, behavior);
                        }
                        window.set_decorations(true);
                        window.set_focusable(true);
                        popup.fit(&window, None, None);
                        window.set_visible(true);
                        window.set_focus();
                        return;
                    }
                    let current = session.generation.load(std::sync::atomic::Ordering::SeqCst);
                    if generation != Some(current) || current == 0 {
                        return;
                    }
                    shown = current;
                    popup.fit(&window, height, anchor);
                    scan::live::visible(&window, true);
                    return;
                }
                if generation.unwrap_or(0) == 0 {
                    popup.fit(&window, height, anchor)
                }
            }
            Event::UserEvent(Message::Result(data)) => {
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(generation) = data["generation"].as_u64().filter(|n| *n != 0) {
                    if live.as_ref().is_none_or(|s| {
                        s.generation.load(std::sync::atomic::Ordering::SeqCst) != generation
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
                }
                #[cfg(any(windows, target_os = "macos"))]
                if data["type"] == "init" && enable_tray {
                    match tray::build(activation.clone()) {
                        Ok(icon) => tray = Some(icon),
                        Err(error) => {
                            eprintln!("Tray: {error}");
                            if background {
                                window.set_visible(true);
                            }
                        }
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                if let (Some(icon), Some(id)) = (&tray, data["language"].as_str()) {
                    let label = data["profiles"][id]["name"].as_str().unwrap_or(id);
                    let _ = icon.set_tooltip(Some(format!("Wordcel Rust Dev · {label}")));
                }
                if data["type"] == "init" {
                    if let Some(server) = owner.take() {
                        let proxy = activation.clone();
                        std::thread::spawn(move || loop {
                            if let Ok(request) = server.next() {
                                if proxy.send_event(Message::Activate(request)).is_err() {
                                    break;
                                }
                            }
                        });
                    }
                }
                if let Err(error) = view.evaluate_script(&format!("window.receive({data})")) {
                    eprintln!("Web view: {error}");
                    *control = ControlFlow::Exit;
                }
            }
            _ => {}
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
