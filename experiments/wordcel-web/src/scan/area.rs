use super::{platform::Display, Provider, Recognizer};
use crate::Message;
use image::{DynamicImage, GenericImageView};
use softbuffer::{Context, Surface};
use std::sync::Arc;
use tao::{
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{EventLoopProxy, EventLoopWindowTarget},
    keyboard::KeyCode,
    monitor::MonitorHandle,
    window::{CursorIcon, Window, WindowBuilder, WindowId},
};
use wordcel_web::{
    region::{passage, Drag},
    Result,
};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Saved {
    monitor: String,
    bounds: [i32; 4],
    scale: f64,
    pixels: [u32; 2],
    crop: [u32; 4],
}
impl Saved {
    fn identity(m: &MonitorHandle) -> String {
        #[cfg(target_os = "macos")]
        use tao::platform::macos::MonitorHandleExtMacOS;
        #[cfg(windows)]
        use tao::platform::windows::MonitorHandleExtWindows;
        m.native_id().to_string()
    }
    fn valid(&self) -> bool {
        (0..2).all(|i| {
            self.crop[i + 2] > 0
                && self.crop[i]
                    .checked_add(self.crop[i + 2])
                    .is_some_and(|end| end <= self.pixels[i])
        })
    }
    fn restore(&self, window: &Window) -> Option<Region> {
        if !self.valid() {
            return None;
        }
        let screen = window.available_monitors().find(|m| {
            Self::identity(m) == self.monitor
                && m.scale_factor() == self.scale
                && [m.size().width, m.size().height] == self.pixels
        })?;
        let screen = Display::from_handle(&screen).ok()?;
        (screen.bounds == self.bounds).then_some(Region {
            screen,
            pixels: self.pixels,
            crop: self.crop,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Region {
    pub screen: Display,
    pixels: [u32; 2],
    crop: [u32; 4],
}

impl Region {
    pub fn overlaps(&self, window: &Window) -> bool {
        if !window.is_visible() {
            return false;
        }
        let Ok(position) = window.outer_position() else {
            return true;
        };
        let size = window.outer_size();
        #[cfg(windows)]
        let (position, size) = ([position.x, position.y], [size.width, size.height]);
        #[cfg(target_os = "macos")]
        let (position, size) = {
            let position = position.to_logical::<i32>(window.scale_factor());
            let size = size.to_logical::<u32>(window.scale_factor());
            ([position.x, position.y], [size.width, size.height])
        };
        (0..2).all(|axis| {
            let bounds = self.screen.bounds;
            let scale = bounds[axis + 2] as f64 / self.pixels[axis] as f64;
            let start = bounds[axis] as f64 + self.crop[axis] as f64 * scale;
            let end = start + self.crop[axis + 2] as f64 * scale;
            (position[axis] as f64) < end && (position[axis] as f64 + size[axis] as f64) > start
        })
    }
    pub fn local(&self, screen: Display, point: [i32; 2]) -> Option<[i32; 2]> {
        if !self.screen.same_monitor(screen) {
            return None;
        }
        let pixel = screen.pixel(point, self.pixels);
        let [x, y, w, h] = self.crop;
        let (a, b) = (pixel[0] - x as i32, pixel[1] - y as i32);
        ((0..w as i32).contains(&a) && (0..h as i32).contains(&b)).then_some([a, b])
    }
    pub fn capture(&self, screen: Display) -> Result<DynamicImage> {
        if !self.screen.same_monitor(screen) {
            return Err("Select the area again.".into());
        }
        #[cfg(windows)]
        {
            // Continuous OCR needs only the selected pixels, even over a borderless window.
            screen.capture_region(self.crop)
        }
        #[cfg(target_os = "macos")]
        {
            let image = screen.capture()?;
            if image.dimensions() != self.pixels.into() {
                return Err("Display scale changed.".into());
            }
            let [x, y, w, h] = self.crop;
            Ok(image.crop_imm(x, y, w, h))
        }
    }
}

pub enum Event {
    Selected(u64, Region),
    Frozen(u64, std::result::Result<Vec<Snapshot>, String>),
    Text(u64, std::result::Result<String, String>),
}
pub struct Snapshot {
    screen: Display,
    image: DynamicImage,
    lit: Vec<u32>,
    dim: Vec<u32>,
}
impl Snapshot {
    fn new(screen: Display) -> Result<Self> {
        let image = screen.capture()?;
        let (lit, dim) = image
            .pixels()
            .map(|(_, _, p)| {
                let [r, g, b, _] = p.0;
                let pack = |v: u32| {
                    ((r as u32 * v / 255) << 16)
                        | ((g as u32 * v / 255) << 8)
                        | (b as u32 * v / 255)
                };
                (pack(255), pack(155))
            })
            .unzip();
        Ok(Self {
            screen,
            image,
            lit,
            dim,
        })
    }
}

struct Overlay {
    surface: Surface<Arc<Window>, Arc<Window>>,
    window: Arc<Window>,
    snapshot: Snapshot,
    point: [f64; 2],
    start: Option<[f64; 2]>,
}

fn draw(buffer: &mut [u32], width: usize, lit: &[u32], dim: &[u32], rect: Option<[u32; 4]>) {
    buffer.copy_from_slice(dim);
    if let Some([x, y, w, h]) = rect {
        for row in y..y + h {
            let i = row as usize * width + x as usize;
            let j = i + w as usize;
            if row == y || row + 1 == y + h {
                buffer[i..j].fill(0xffffff);
            } else {
                buffer[i..j].copy_from_slice(&lit[i..j]);
                buffer[i] = 0xffffff;
                buffer[j - 1] = 0xffffff;
            }
        }
    }
}

fn selector(monitor: &MonitorHandle) -> WindowBuilder {
    let builder = WindowBuilder::new();
    #[cfg(windows)]
    let builder = {
        use tao::platform::windows::WindowBuilderExtWindows;
        builder
            .with_undecorated_shadow(false)
            .with_skip_taskbar(true)
    };
    builder
        .with_title("Wordcel · Grab text")
        .with_visible(false)
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top(true)
        .with_visible_on_all_workspaces(true)
        .with_position(monitor.position())
        .with_inner_size(monitor.size())
}

impl Overlay {
    fn new(
        target: &EventLoopWindowTarget<Message>,
        monitor: &MonitorHandle,
        snapshot: Snapshot,
    ) -> Result<Self> {
        let window = Arc::new(selector(monitor).build(target)?);
        super::platform::disable_transitions(&window);
        window.set_cursor_icon(CursorIcon::Crosshair);
        let context = Context::new(window.clone())?;
        let mut surface = Surface::new(&context, window.clone())?;
        let (w, h) = snapshot.image.dimensions();
        surface.resize(w.try_into()?, h.try_into()?)?;
        let mut overlay = Self {
            surface,
            window,
            snapshot,
            point: [0.; 2],
            start: None,
        };
        overlay.paint()?;
        Ok(overlay)
    }
    fn crop(&self) -> Option<[u32; 4]> {
        let w = self
            .window
            .inner_size()
            .to_logical::<u32>(self.window.scale_factor());
        let drag = Drag {
            start: self.start?,
            end: self.point,
            size: [w.width, w.height],
        };
        drag.crop(self.snapshot.image.dimensions().into())
    }
    fn paint(&mut self) -> Result<()> {
        let rect = self.crop();
        let s = &self.snapshot;
        let mut buffer = self.surface.buffer_mut()?;
        draw(&mut buffer, s.image.width() as usize, &s.lit, &s.dim, rect);
        buffer.present()?;
        Ok(())
    }
}

#[derive(Default)]
pub struct Area {
    generation: u64,
    monitors: Vec<MonitorHandle>,
    overlays: Vec<Overlay>,
    restore: bool,
    excluded: bool,
    provider: Provider,
    busy: bool,
    hover: bool,
    pub selected: Option<Region>,
    pub saved: Option<Saved>,
}
impl Area {
    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn restore(&mut self, window: &Window) -> bool {
        self.selected = self.saved.as_ref().and_then(|s| s.restore(window));
        self.selected.is_some()
    }
    pub fn start(
        &mut self,
        window: &Window,
        provider: Provider,
        hover: bool,
        proxy: EventLoopProxy<Message>,
    ) -> Result<()> {
        if self.busy {
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        if !objc2_core_graphics::CGPreflightScreenCaptureAccess()
            && !objc2_core_graphics::CGRequestScreenCaptureAccess()
        {
            return Err("Allow Screen Recording for Wordcel in System Settings.".into());
        }
        self.monitors = window.available_monitors().collect();
        if self.monitors.is_empty() {
            return Err("No display available.".into());
        }
        self.restore = hover && window.is_visible();
        self.provider = provider;
        self.hover = hover;
        self.generation += 1;
        self.busy = true;
        if self.restore {
            window.set_visible(false);
        } else if window.is_visible() {
            self.excluded = super::platform::exclude(window, true);
        }
        let id = self.generation;
        let monitors = self.monitors.clone();
        std::thread::spawn(move || {
            let result = monitors
                .iter()
                .map(|m| Display::from_handle(m).and_then(Snapshot::new))
                .collect::<Result<Vec<_>>>()
                .map_err(|e| e.to_string());
            let _ = proxy.send_event(Message::Area(Event::Frozen(id, result)));
        });
        Ok(())
    }

    fn finish_capture(&mut self, window: &Window) {
        if std::mem::take(&mut self.excluded) {
            super::platform::exclude(window, false);
        }
    }

    pub fn cancel(&mut self, window: &Window) {
        if !self.busy {
            return;
        }
        self.generation += 1;
        self.finish_capture(window);
        self.overlays.clear();
        self.monitors.clear();
        self.busy = false;
        if self.restore {
            window.set_visible(true);
        }
    }

    pub fn handle(
        &mut self,
        target: &EventLoopWindowTarget<Message>,
        window: &Window,
        event: Event,
    ) -> Result<()> {
        match event {
            Event::Frozen(id, result) if self.generation == id => {
                self.finish_capture(window);
                let frames = result?;
                if !window
                    .available_monitors()
                    .eq(self.monitors.iter().cloned())
                {
                    return Err("Displays changed.".into());
                }
                self.overlays = self
                    .monitors
                    .iter()
                    .zip(frames)
                    .map(|(m, s)| Overlay::new(target, m, s))
                    .collect::<Result<_>>()?;
                let (pointer, _) = Display::pointer()?;
                for overlay in &self.overlays {
                    overlay.window.set_visible(true);
                    overlay.window.request_redraw();
                }
                if let Some(active) = self
                    .overlays
                    .iter()
                    .find(|o| o.snapshot.screen.bounds == pointer.bounds)
                {
                    active.window.set_focus();
                }
            }
            Event::Selected(id, region) if self.generation == id => {
                let monitor = self
                    .monitors
                    .iter()
                    .find(|m| Display::from_handle(m).is_ok_and(|s| s.same_monitor(region.screen)))
                    .ok_or("Displays changed.")?;
                self.saved = Some(Saved {
                    monitor: Saved::identity(monitor),
                    bounds: region.screen.bounds,
                    scale: monitor.scale_factor(),
                    pixels: region.pixels,
                    crop: region.crop,
                });
                self.restore = false;
                self.cancel(window);
                self.selected = Some(region);
            }
            Event::Text(id, result) if self.generation == id => {
                self.cancel(window);
                let text = result?;
                if text.is_empty() {
                    return Err("No text found.".into());
                }
                arboard::Clipboard::new()?.set_text(text)?;
            }
            _ => {}
        }
        Ok(())
    }

    pub fn redraw(&mut self, id: WindowId) -> Result<()> {
        if let Some(overlay) = self.overlays.iter_mut().find(|o| o.window.id() == id) {
            overlay.paint()?;
        }
        Ok(())
    }
    pub fn input(
        &mut self,
        window: &Window,
        id: WindowId,
        event: WindowEvent,
        proxy: EventLoopProxy<Message>,
    ) {
        let Some(overlay) = self.overlays.iter_mut().find(|o| o.window.id() == id) else {
            return;
        };
        match event {
            WindowEvent::ScaleFactorChanged { .. } => self.cancel(window),
            WindowEvent::CloseRequested
            | WindowEvent::MouseInput {
                button: MouseButton::Right,
                state: ElementState::Pressed,
                ..
            } => self.cancel(window),
            WindowEvent::KeyboardInput { event, .. } if event.physical_key == KeyCode::Escape => {
                self.cancel(window)
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f64>(overlay.window.scale_factor());
                overlay.point = [p.x, p.y];
                if overlay.start.is_some() {
                    overlay.window.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } => {
                overlay.start = Some(overlay.point);
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Released,
                ..
            } => {
                let Some([x, y, w, h]) = overlay.crop() else {
                    overlay.start = None;
                    overlay.window.request_redraw();
                    return;
                };
                if self.hover {
                    let region = Region {
                        screen: overlay.snapshot.screen,
                        pixels: overlay.snapshot.image.dimensions().into(),
                        crop: [x, y, w, h],
                    };
                    let _ =
                        proxy.send_event(Message::Area(Event::Selected(self.generation, region)));
                    return;
                }
                let crop = overlay.snapshot.image.crop_imm(x, y, w, h);
                self.overlays.clear();
                let generation = self.generation;
                let provider = self.provider.clone();
                std::thread::spawn(move || {
                    let text = Recognizer::new(&provider)
                        .and_then(|engine| engine.scan(crop))
                        .map(|blocks| passage(&blocks))
                        .map_err(|e| e.to_string());
                    let _ = proxy.send_event(Message::Area(Event::Text(generation, text)));
                });
            }
            _ => {}
        }
    }
}
#[test]
fn overlay_shades_only_outside_drag() {
    let mut buf = [0; 25];
    draw(&mut buf, 5, &[22; 25], &[11; 25], Some([1, 1, 3, 3]));
    assert_eq!(buf[10..15], [11, 0xffffff, 22, 0xffffff, 11]);
    assert_eq!(buf[0..5], [11; 5]);
    assert_eq!(buf[6..9], [0xffffff; 3]);
}

#[test]
fn persisted_rect_must_fit_the_original_frame() {
    let mut saved = Saved {
        monitor: "1".into(),
        bounds: [-1280, 0, 1280, 720],
        scale: 2.,
        pixels: [2560, 1440],
        crop: [1600, 1000, 960, 440],
    };
    assert!(saved.valid());
    for crop in [[1600, 1000, 961, 440], [0, 0, 1, 0], [0, u32::MAX, 1, 2]] {
        saved.crop = crop;
        assert!(!saved.valid());
    }
}

#[cfg(windows)]
#[test]
fn selector_matches_monitor_without_activation() -> Result<()> {
    use tao::{event_loop::EventLoopBuilder, platform::windows::EventLoopBuilderExtWindows};
    let target = EventLoopBuilder::new().with_any_thread(true).build();
    for monitor in target.available_monitors() {
        let window = selector(&monitor).build(&target)?;
        assert!(!window.is_visible());
        assert_eq!(
            (
                window.outer_position()?,
                window.inner_position()?,
                window.outer_size(),
                window.inner_size()
            ),
            (
                monitor.position(),
                monitor.position(),
                monitor.size(),
                monitor.size()
            )
        );
    }
    Ok(())
}
