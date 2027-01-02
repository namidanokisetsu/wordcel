use crate::Message;
use tao::{
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::EventLoopWindowTarget,
    window::{Window, WindowBuilder, WindowId},
};
use wordcel_web::ocr::BoundingBox;

#[derive(Clone, Copy)]
pub struct HoverMotion {
    pub generation: u64,
    pub point: [i64; 2],
    pub hit_area: Option<[i64; 4]>,
}

impl HoverMotion {
    pub fn new(
        generation: u64,
        screen: super::Display,
        point: [i32; 2],
        word: BoundingBox,
        pixels: [u32; 2],
        protect_click: bool,
    ) -> Self {
        let [left, top, width, height] = screen.bounds.map(i64::from);
        let point = [left + i64::from(point[0]), top + i64::from(point[1])];
        let hit_area = protect_click.then(|| {
            let [sx, sy] = screen.ocr_scale(pixels);
            let x = left as f64 + (word.center_x - word.width / 2.) / sx;
            let y = top as f64 + (word.center_y - word.height / 2.) / sy;
            let right = ((x + word.width / sx).ceil() as i64).clamp(left + 1, left + width);
            let bottom = ((y + word.height / sy).ceil() as i64).clamp(top + 1, top + height);
            let x = (x.floor() as i64).clamp(left, right - 1);
            let y = (y.floor() as i64).clamp(top, bottom - 1);
            [x, y, right - x, bottom - y]
        });
        Self {
            generation,
            point,
            hit_area,
        }
    }
}

// Keep mouse events on Wordcel's window, even when macOS has not granted
// permission to suppress global events through an event tap.
pub struct ClickTarget {
    window: Window,
    displayed: Option<(u64, [i64; 4])>,
    pressed: Option<u64>,
}

impl ClickTarget {
    pub fn new(target: &EventLoopWindowTarget<Message>) -> Result<Self, tao::error::OsError> {
        let window = WindowBuilder::new()
            .with_title("Wordcel hover target")
            .with_visible(false)
            .with_focused(false)
            .with_focusable(false)
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top(true)
            .with_transparent(true)
            // A fully transparent window passes input through on macOS.
            .with_background_color((0, 0, 0, 3))
            .build(target)?;
        super::disable_transitions(&window);
        super::configure(&window);
        Ok(Self {
            window,
            displayed: None,
            pressed: None,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn show(&mut self, motion: HoverMotion) {
        let Some(rect) = motion.hit_area else {
            self.hide();
            return;
        };
        if self.pressed.is_none() && self.displayed != Some((motion.generation, rect)) {
            super::place_popup(&self.window, rect);
            if self.displayed.is_none() {
                super::visible(&self.window, true);
            }
            self.displayed = Some((motion.generation, rect));
        }
    }

    pub fn hide(&mut self) {
        // Keep ownership of the mouse-up when the hold key is released first.
        if self.pressed.is_none() && self.displayed.take().is_some() {
            super::visible(&self.window, false);
        }
    }

    pub fn event(&mut self, event: WindowEvent) -> Option<u64> {
        match event {
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.pressed = self.displayed.map(|(generation, _)| generation);
                None
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                let generation = self.pressed.take();
                self.hide();
                generation
            }
            _ => None,
        }
    }
}
