use crate::Message;
use tao::event_loop::EventLoopProxy;
use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    Icon, TrayIcon, TrayIconBuilder,
};
use wordcel_web::Result;

pub struct Tray {
    icon: TrayIcon,
    profiles: Submenu,
    hover: CheckMenuItem,
    area: MenuItem,
    copy: MenuItem,
}
impl Tray {
    pub fn place(&self, window: &tao::window::Window, size: [u32; 2]) {
        crate::scan::place_search(window, self.icon.rect(), size);
    }
    pub fn hover(&self, active: bool) {
        self.hover.set_checked(active);
        self.copy.set_enabled(active);
        self.area.set_enabled(active);
    }
    pub fn update(&self, data: &serde_json::Value) -> Result<()> {
        let Some(active) = data["language"].as_str() else {
            return Ok(());
        };
        let Some(ids) = data["languages"].as_array() else {
            return Ok(());
        };
        let label = |id: &str| {
            data["profiles"][id]["name"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| id.to_uppercase())
        };
        let title = label(active);
        self.icon
            .set_tooltip(Some(format!("Wordcel Rust Dev · {title}")))?;
        self.profiles.set_text(title.replace('&', "&&"));
        for item in self.profiles.items() {
            if let tray_icon::menu::MenuItemKind::Check(check) = item {
                self.profiles.remove(&check)?;
            }
        }
        for id in ids.iter().filter_map(|v| v.as_str()) {
            self.profiles.append(&CheckMenuItem::with_id(
                format!("select:{id}"),
                label(id).replace('&', "&&"),
                true,
                id == active,
                None,
            ))?;
        }
        Ok(())
    }
}
pub fn build(proxy: EventLoopProxy<Message>) -> Result<Tray> {
    let image = image::load_from_memory_with_format(
        include_bytes!("../resources/icon.ico"),
        image::ImageFormat::Ico,
    )?
    .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
    .into_rgba8();
    let icon = Icon::from_rgba(image.into_raw(), 32, 32)?;
    let menu = Menu::new();
    let profiles = Submenu::new("Profile", true);
    let hover = CheckMenuItem::with_id("hover", "Hover scan", true, false, None);
    let area = MenuItem::with_id("area", "Select hover area", false, None);
    let copy = MenuItem::with_id("copyHover", "Copy hover area", false, None);
    for (id, title) in [
        ("search", "Search"),
        ("scan", "Scan"),
        ("grab", "Grab text"),
        ("visits", "History"),
        ("profile", "Profiles"),
        ("quit", "Quit"),
    ] {
        if id == "grab" {
            menu.append(&hover)?;
            menu.append(&area)?;
            menu.append(&copy)?;
        }
        if id == "profile" {
            menu.append(&profiles)?;
        }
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
    Ok(Tray {
        icon: tray,
        hover,
        area,
        copy,
        profiles,
    })
}
