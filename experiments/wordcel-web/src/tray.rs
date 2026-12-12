use crate::Message;
use tao::event_loop::EventLoopProxy;
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, TrayIcon, TrayIconBuilder,
};
use wordcel_web::Result;

pub fn build(proxy: EventLoopProxy<Message>) -> Result<TrayIcon> {
    let image = image::load_from_memory_with_format(
        include_bytes!("../../../src/wordcel/resources/icon.ico"),
        image::ImageFormat::Ico,
    )?
    .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
    .into_rgba8();
    let icon = Icon::from_rgba(image.into_raw(), 32, 32)?;
    let menu = Menu::new();
    for (id, title) in [
        ("search", "Search"),
        ("scan", "Scan"),
        ("visits", "History"),
        ("profile", "Profiles"),
        ("quit", "Quit"),
    ] {
        if id == "quit" {
            menu.append(&PredefinedMenuItem::separator())?;
        }
        menu.append(&MenuItem::with_id(id, title, true, None))?;
    }
    let tray = TrayIconBuilder::new()
        .with_tooltip("Wordcel Rust Dev")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(cfg!(target_os = "macos"))
        .with_icon(icon)
        .build()?;
    #[cfg(windows)]
    {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
        let clicks = proxy.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                let _ = clicks.send_event(Message::Tray("search".into()));
            }
        }));
    }
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let _ = proxy.send_event(Message::Tray(event.id.0));
    }));
    Ok(tray)
}
