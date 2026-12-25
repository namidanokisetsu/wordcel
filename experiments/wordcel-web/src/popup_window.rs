use crate::placement::Placement;
use serde::{Deserialize, Serialize};
use tao::dpi::{LogicalSize, Position};
use tao::window::Window;

#[derive(Serialize, Deserialize)]
pub struct HoverAnchor {
    point: [i64; 2],
    area: [i64; 4],
    origin: [i32; 2],
    scale: f64,
    preference: String,
    vertical: bool,
    expand_down: bool,
    source: Option<[i64; 4]>,
}

impl HoverAnchor {
    #[cfg(any(windows, target_os = "macos"))]
    pub fn place_selection(window: &Window, size: [u32; 2]) -> Option<()> {
        let (screen, point) = crate::scan::Display::pointer().ok()?;
        let anchor: Self = serde_json::from_value(screen.anchor(point, false)).ok()?;
        let size = size.map(i64::from);
        let [x, y, w, h] = anchor.placement().geometry(size, size)?;
        window.set_outer_position(anchor.position(x, y));
        window.set_inner_size(LogicalSize::new(w as f64, h as f64));
        Some(())
    }

    fn position(&self, x: i64, y: i64) -> Position {
        #[cfg(target_os = "windows")]
        {
            // Qt keeps Windows display origins in physical pixels and scales coordinates within each display.
            let pixel = |coord: i64, origin: i32| {
                (f64::from(origin) + (coord as f64 - f64::from(origin)) * self.scale).round() as i32
            };
            tao::dpi::PhysicalPosition::new(pixel(x, self.origin[0]), pixel(y, self.origin[1]))
                .into()
        }
        #[cfg(not(target_os = "windows"))]
        {
            tao::dpi::LogicalPosition::new(x as f64, y as f64).into()
        }
    }

    fn placement(&self) -> Placement<'_> {
        Placement {
            point: self.point,
            area: self.area,
            source: self.source,
            preference: &self.preference,
            vertical: self.vertical,
            expand_down: self.expand_down,
        }
    }
}

#[derive(Default)]
pub struct PopupWindow {
    #[cfg(windows)]
    source_focus: Option<isize>,
    #[cfg(target_os = "macos")]
    saved_behavior: Option<(
        objc2_app_kit::NSWindowCollectionBehavior,
        objc2_app_kit::NSWindowStyleMask,
    )>,
    search: Option<(LogicalSize<f64>, Option<Position>)>,
    peek: Option<(HoverAnchor, [i64; 4])>,
    entered: bool,
}

#[cfg(windows)]
pub fn shape(window: &Window, rounded: bool) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::{Foundation::HWND, Graphics::Gdi::*};
    let hwnd = HWND(window.hwnd() as _);
    unsafe {
        if !rounded {
            SetWindowRgn(hwnd, None, true);
            return;
        }
        let size = window.outer_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        // Match the CSS frame radius and include GDI's excluded bottom/right edge.
        let diameter = (16.0 * window.scale_factor()).round() as i32;
        let region = CreateRoundRectRgn(
            0,
            0,
            size.width as i32 + 1,
            size.height as i32 + 1,
            diameter,
            diameter,
        );
        if !region.is_invalid() && SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
        }
    }
}

fn entry_path(along: f64, across: f64, target: f64, position: f64, depth: f64, width: f64) -> bool {
    if (0.0..=depth).contains(&along) {
        return false;
    }
    let edge = if along < 0. { 0. } else { depth };
    let progress = (target - along) / (edge - along);
    let start = across * (1. - progress);
    (0.0..=1.0).contains(&progress) && (start..=start + width * progress).contains(&position)
}

#[test]
fn cursor_can_travel_to_either_edge() {
    assert!(entry_path(-20., 30., -10., 40., 200., 100.));
    assert!(entry_path(220., 30., 210., 40., 200., 100.));
    assert!(!entry_path(-20., 30., -10., 80., 200., 100.));
}

pub fn contains_cursor(window: &Window) -> bool {
    let (Ok(point), Ok(origin)) = (window.cursor_position(), window.outer_position()) else {
        return true;
    };
    let size = window.outer_size();
    (0.0..f64::from(size.width)).contains(&(point.x - f64::from(origin.x)))
        && (0.0..f64::from(size.height)).contains(&(point.y - f64::from(origin.y)))
}

impl PopupWindow {
    fn remember_search(&mut self, window: &Window) {
        let scale = window.scale_factor();
        let inner = window.inner_size().to_logical::<f64>(scale);
        self.search.get_or_insert_with(|| {
            let position = window.outer_position().ok().map(|pos| {
                #[cfg(target_os = "macos")]
                {
                    Position::from(pos.to_logical::<f64>(scale))
                }
                #[cfg(not(target_os = "macos"))]
                {
                    Position::from(pos)
                }
            });
            (inner, position)
        });
    }
    #[cfg(any(windows, target_os = "macos"))]
    pub fn left(&mut self, window: &Window, grace: f64) -> bool {
        let (Ok(point), Ok(origin)) = (window.cursor_position(), window.outer_position()) else {
            return false;
        };
        let size = window.outer_size();
        let scale = window.scale_factor();
        let x = point.x - f64::from(origin.x);
        let y = point.y - f64::from(origin.y);
        let (w, h) = (f64::from(size.width), f64::from(size.height));
        let margin = grace * scale;
        if x >= 0. && y >= 0. && x < w && y < h {
            self.entered = true;
        }
        if x >= -margin && y >= -margin && x < w + margin && y < h + margin {
            return false;
        }
        if let Some((a, _)) = self.peek.as_ref().filter(|_| !self.entered) {
            let start = a.position(a.point[0], a.point[1]).to_physical::<f64>(scale);
            let (ax, ay) = (start.x - f64::from(origin.x), start.y - f64::from(origin.y));
            if if a.vertical {
                entry_path(ax, ay, x, y, w, h)
            } else {
                entry_path(ay, ax, y, x, h, w)
            } {
                return false;
            }
        }
        true
    }

    pub fn is_search(&self) -> bool {
        self.search.is_none()
    }
    #[cfg(windows)]
    pub fn remember_source_focus(&mut self, window: &Window) {
        use tao::platform::windows::WindowExtWindows;
        use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        let foreground = unsafe { GetForegroundWindow().0 as isize };
        if foreground != 0 && foreground != window.hwnd() {
            self.source_focus = Some(foreground);
        }
    }
    #[cfg(windows)]
    pub fn restore_source_focus(&mut self, window: &Window) {
        use tao::platform::windows::WindowExtWindows;
        use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
        if let Some(source) = self.source_focus.take() {
            let source = HWND(source as _);
            unsafe {
                if GetForegroundWindow().0 as isize == window.hwnd()
                    && IsWindow(Some(source)).as_bool()
                    && IsWindowVisible(source).as_bool()
                    && !IsIconic(source).as_bool()
                {
                    let _ = SetForegroundWindow(source);
                }
            }
        }
    }
    #[cfg(any(windows, target_os = "macos"))]
    pub fn begin_scan(&mut self, window: &Window) {
        window.set_visible(false);
        self.remember_search(window);
        window.set_inner_size(LogicalSize::new(480., 340.));
        window.set_focusable(false);
        #[cfg(target_os = "macos")]
        {
            self.saved_behavior = Some(crate::scan::macos::configure(window));
        }
        window.set_always_on_top(true);
    }
    #[cfg(any(windows, target_os = "macos"))]
    pub fn end_scan(&mut self, window: &Window) {
        #[cfg(windows)]
        {
            self.source_focus = None;
        }
        crate::scan::live::visible(window, false);
        #[cfg(windows)]
        window.set_visible(false);
        crate::scan::live::exclude(window, false);
        #[cfg(target_os = "macos")]
        if let Some(behavior) = self.saved_behavior.take() {
            crate::scan::macos::restore(window, behavior);
        }
        window.set_focusable(true);
        self.fit(window, None, None);
    }

    pub fn fit(&mut self, window: &Window, height: Option<u32>, anchor: Option<HoverAnchor>) {
        let Some(target) = height else {
            self.peek = None;
            if let Some((size, position)) = self.search.take() {
                if let Some(position) = position {
                    window.set_outer_position(position);
                }
                window.set_inner_size(size);
            }
            return;
        };
        let scale = window.scale_factor();
        let inner = window.inner_size().to_logical::<f64>(scale);
        self.remember_search(window);
        let outer = window.outer_size().to_logical::<f64>(scale);
        let frame_w = (outer.width - inner.width).round() as i64;
        let frame_h = (outer.height - inner.height).round() as i64;
        let width = inner.width.round() as i64 + frame_w;
        let requested = [width, i64::from(target) + frame_h];
        self.peek = if let Some(mut anchor) = anchor {
            // Reserve the pinned footprint above the source before showing the preview.
            anchor.expand_down = true;
            self.entered = false;
            let expanded = [width, 340 + frame_h];
            anchor
                .placement()
                .geometry(requested, expanded)
                .map(|rect| (anchor, rect))
        } else {
            self.peek.take().and_then(|(anchor, previous)| {
                // Respect a manual move between opening the preview and clicking Pin.
                if window.outer_position().ok()?
                    != anchor.position(previous[0], previous[1]).to_physical(scale)
                {
                    return None;
                }
                let rect = anchor.placement().resized(previous, requested);
                Some((anchor, rect))
            })
        };
        if let Some((anchor, [x, y, w, h])) = &self.peek {
            let position = anchor.position(*x, *y);
            if window.outer_position().ok() != Some(position.to_physical(scale)) {
                window.set_outer_position(position);
            }
            let size = LogicalSize::new((w - frame_w).max(1) as f64, (h - frame_h).max(1) as f64);
            if window.inner_size() != size.to_physical(scale) {
                window.set_inner_size(size);
            }
        } else {
            let size = LogicalSize::new(inner.width, f64::from(target));
            if window.inner_size() != size.to_physical(scale) {
                window.set_inner_size(size);
            }
        }
    }
}
