use crate::Message;
use tao::event_loop::EventLoopProxy;
use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    Icon, TrayIcon, TrayIconBuilder,
};
use wordcel_web::Result;

pub struct Tray {
    icon: TrayIcon,
    #[cfg(windows)]
    badges: std::collections::HashMap<String, Icon>,
    language: String,
    profiles: Submenu,
    hover: CheckMenuItem,
    area: MenuItem,
    copy: MenuItem,
}
impl Tray {
    pub fn place(&self, window: &tao::window::Window, size: [u32; 2]) {
        #[cfg(windows)]
        crate::scan::place_search(window, self.icon.rect(), size);
        #[cfg(target_os = "macos")]
        crate::scan::place_search(window, self.icon.ns_status_item().as_deref(), size);
    }
    pub fn hover(&self, active: bool) {
        self.hover.set_checked(active);
        self.copy.set_enabled(active);
        self.area.set_enabled(active);
    }
    pub fn update(&mut self, data: &serde_json::Value) -> Result<()> {
        let Some(active) = data["language"].as_str() else {
            return Ok(());
        };
        let Some(ids) = data["languages"].as_array() else {
            return Ok(());
        };
        let labels = &data["profiles"];
        if !labels.is_object() {
            return Ok(());
        }
        let label = |id: &str| profile_label(&labels[id], id);
        let title = label(active);
        let language = data["profiles"][active]["language"]
            .as_str()
            .unwrap_or(active);
        let code = language
            .split('-')
            .next()
            .unwrap_or_default()
            .to_uppercase();
        if self.language != code {
            #[cfg(windows)]
            {
                if !self.badges.contains_key(&code) {
                    self.badges.insert(
                        code.clone(),
                        Icon::from_rgba(badge(&code)?.into_raw(), 64, 64)?,
                    );
                }
                self.icon.set_icon(Some(self.badges[&code].clone()))?;
            }
            #[cfg(target_os = "macos")]
            self.icon.set_title(Some(&code));
            self.language = code;
        }
        self.icon
            .set_tooltip(Some(format!("Wordcel: {title} ({language})")))?;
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
fn profile_label(profile: &serde_json::Value, id: &str) -> String {
    if let Some(name) = profile["name"].as_str().filter(|name| !name.trim().is_empty()) {
        return name.to_owned();
    }
    match profile["language"].as_str().unwrap_or(id) {
        "en" => "English".into(),
        "ja" => "Japanese".into(),
        "tr" => "Turkish".into(),
        code => code.to_uppercase(),
    }
}

#[test]
fn tray_labels_keep_custom_names_and_expand_default_profiles() {
    use serde_json::json;
    assert_eq!(profile_label(&json!({"name":"jp","language":"ja"}), "profile-1"), "jp");
    assert_eq!(profile_label(&json!({"language":"ja"}), "ja"), "Japanese");
    assert_eq!(profile_label(&json!({"language":"tr"}), "tr"), "Turkish");
    assert_eq!(profile_label(&json!({"language":"en"}), "en"), "English");
}

#[cfg(windows)]
fn badge(code: &str) -> Result<image::RgbaImage> {
    use ab_glyph::{point, Font, FontRef, ScaleFont, VariableFont};
    let mut image = image::load_from_memory_with_format(
        include_bytes!("../resources/icon.ico"),
        image::ImageFormat::Ico,
    )?
    .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
    .into_rgba8();
    // Same 38 by 25 badge on the 64-pixel mark as TrayLanguageIcons.
    for y in 39u32..64 {
        for x in 26u32..64 {
            let dx = x.abs_diff(x.clamp(31, 58));
            let dy = y.abs_diff(y.clamp(44, 58));
            if dx * dx + dy * dy <= 25 {
                image.put_pixel(x, y, image::Rgba([40, 62, 82, 255]));
            }
        }
    }
    let mut font = FontRef::try_from_slice(include_bytes!("../resources/fonts/NotoSans.ttf"))?;
    font.set_variation(b"wght", 700.);
    let (mut width, mut top, mut bottom) = (0f32, 0f32, 0f32);
    for id in code.chars().map(|c| font.glyph_id(c)) {
        width += font.h_advance_unscaled(id);
        if let Some(outline) = font.outline(id) {
            top = top.max(outline.bounds.min.y);
            bottom = bottom.min(outline.bounds.max.y);
        }
    }
    let factor = (34. / width)
        .min(21. / (top - bottom))
        .min(24. / font.units_per_em().unwrap_or(1000.));
    let scale = font.height_unscaled() * factor;
    let scaled = font.as_scaled(scale);
    let mut x = 45. - width * factor / 2.;
    let baseline = 51.5 + (top + bottom) * factor / 2.;
    for c in code.chars() {
        let glyph = font
            .glyph_id(c)
            .with_scale_and_position(scale, point(x, baseline));
        x += scaled.h_advance(glyph.id);
        if let Some(outline) = font.outline_glyph(glyph) {
            let origin = outline.px_bounds().min;
            outline.draw(|x, y, coverage| {
                if let Some(p) = image.get_pixel_mut_checked(
                    (origin.x as i32 + x as i32) as u32,
                    (origin.y as i32 + y as i32) as u32,
                ) {
                    for channel in &mut p.0[..3] {
                        *channel =
                            (*channel as f32 + (255. - *channel as f32) * coverage).round() as u8;
                    }
                }
            });
        }
    }
    Ok(image)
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
        ("more", "Settings"),
        ("quit", "Quit"),
    ] {
        if id == "grab" {
            menu.append(&hover)?;
            menu.append(&area)?;
            menu.append(&copy)?;
        }
        if id == "more" {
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
        .with_menu_on_left_click(false)
        .with_icon(icon)
        .build()?;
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
        #[cfg(windows)]
        badges: Default::default(),
        language: String::new(),
        hover,
        area,
        copy,
        profiles,
    })
}

#[cfg(all(test, windows))]
#[test]
fn language_badges_fit_the_mark() -> Result<()> {
    for label in ["TR", "JA", "ENG"] {
        let icon = badge(label)?;
        let ink: Vec<_> = icon
            .enumerate_pixels()
            .filter(|(x, y, p)| (31..=58).contains(x) && *y >= 39 && p[0] > 180)
            .collect();
        assert!(ink.len() > 40);
        assert!(ink.iter().all(|(_, y, _)| (40..63).contains(y)));
    }
    Ok(())
}
