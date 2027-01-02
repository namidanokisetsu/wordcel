use crate::placement::Placement;
use serde::{Deserialize, Serialize};
use tao::dpi::{LogicalSize, Position};
use tao::window::Window;

#[derive(Clone, Serialize, Deserialize)]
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
    #[cfg(target_os = "macos")]
    pub fn with_pointer(mut self, point: [i64; 2]) -> Self {
        self.point = point;
        self
    }

    #[cfg(not(target_os = "macos"))]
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
    #[cfg(target_os = "macos")]
    hover_width: Option<u32>,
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

fn cursor_geometry(window: &Window) -> Option<([f64; 2], [f64; 2], [f64; 2], f64)> {
    let scale = window.scale_factor();
    let size = window.outer_size();
    #[cfg(target_os = "macos")]
    let (point, origin, units) = (
        crate::scan::macos::popup_pointer(),
        crate::scan::macos::popup_origin(window),
        1.,
    );
    #[cfg(not(target_os = "macos"))]
    let (point, origin, units) = {
        let point = window.cursor_position().ok()?;
        let origin = window.outer_position().ok()?;
        (
            [point.x, point.y],
            [f64::from(origin.x), f64::from(origin.y)],
            scale,
        )
    };
    let size = [
        f64::from(size.width) / scale * units,
        f64::from(size.height) / scale * units,
    ];
    Some((point, origin, size, units))
}

pub fn contains_cursor(window: &Window) -> bool {
    let Some(([x, y], [ox, oy], [w, h], _)) = cursor_geometry(window) else {
        return true;
    };
    (0.0..w).contains(&(x - ox)) && (0.0..h).contains(&(y - oy))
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
        let Some(([x, y], [ox, oy], [w, h], units)) = cursor_geometry(window) else {
            return false;
        };
        let (x, y) = (x - ox, y - oy);
        let margin = grace * units;
        if x >= 0. && y >= 0. && x < w && y < h {
            self.entered = true;
        }
        if x >= -margin && y >= -margin && x < w + margin && y < h + margin {
            return false;
        }
        if let Some((a, _)) = self.peek.as_ref().filter(|_| !self.entered) {
            #[cfg(target_os = "macos")]
            let [ax, ay] = a.point.map(|coord| coord as f64);
            #[cfg(not(target_os = "macos"))]
            let [ax, ay] = {
                let start = a.position(a.point[0], a.point[1]).to_physical::<f64>(units);
                [start.x, start.y]
            };
            let (ax, ay) = (ax - ox, ay - oy);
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
        #[cfg(target_os = "macos")]
        let width = self
            .hover_width
            .unwrap_or(crate::scan::macos::DEFAULT_POPUP_WIDTH);
        #[cfg(windows)]
        let width = 480;
        window.set_inner_size(LogicalSize::new(width, 340));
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

    #[cfg(target_os = "macos")]
    pub fn set_hover_width(&mut self, width: u32) -> bool {
        let width = width.max(crate::scan::macos::MINIMUM_POPUP_WIDTH);
        self.hover_width.replace(width) != Some(width)
    }

    #[cfg(target_os = "macos")]
    pub fn clear_preview_geometry(&mut self) {
        self.peek = None;
    }

    #[cfg(target_os = "macos")]
    pub fn move_preview(&mut self, window: &Window, anchor: HoverAnchor) {
        if self.peek.is_some() {
            let height = window
                .inner_size()
                .to_logical::<u32>(window.scale_factor())
                .height;
            self.fit(window, Some(height), Some(anchor));
        }
    }

    #[cfg(target_os = "macos")]
    pub fn follow_pointer(&mut self, window: &Window, point: [i64; 2]) {
        if let Some((anchor, _)) = &self.peek {
            if anchor.point != point {
                self.move_preview(window, anchor.clone().with_pointer(point));
            }
        }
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
        self.peek = if let Some(anchor) = anchor {
            self.entered = false;
            #[cfg(target_os = "macos")]
            let requested = [
                i64::from(
                    self.hover_width
                        .unwrap_or(crate::scan::macos::DEFAULT_POPUP_WIDTH),
                ) + frame_w,
                requested[1],
            ];
            #[cfg(target_os = "macos")]
            let expanded = requested;
            #[cfg(not(target_os = "macos"))]
            let expanded = [width, 340 + frame_h];
            anchor
                .placement()
                .geometry(requested, expanded)
                .map(|rect| {
                    #[cfg(target_os = "macos")]
                    let rect = if anchor.vertical {
                        rect
                    } else {
                        let [left, _, area_width, _] = anchor.area;
                        let [_, y, w, h] = rect;
                        [
                            crate::scan::macos::hover_left(
                                anchor.point[0],
                                left,
                                left + area_width,
                                w,
                            ),
                            y,
                            w,
                            h,
                        ]
                    };
                    (anchor, rect)
                })
        } else {
            self.peek.take().and_then(|(anchor, previous)| {
                // Respect a manual move between opening the preview and clicking Pin.
                #[cfg(target_os = "macos")]
                let moved = crate::scan::macos::popup_origin(window).map(|p| p.round() as i64)
                    != [previous[0], previous[1]];
                #[cfg(not(target_os = "macos"))]
                let moved = window.outer_position().ok()?
                    != anchor.position(previous[0], previous[1]).to_physical(scale);
                if moved {
                    return None;
                }
                let [x, y, w, _] = previous;
                let [_, top, _, screen_height] = anchor.area;
                let height = requested[1].min(screen_height);
                let y = y.clamp(top, top + screen_height - height);
                Some((anchor, [x, y, w, height]))
            })
        };
        if let Some((_anchor, rect)) = &self.peek {
            #[cfg(target_os = "macos")]
            crate::scan::macos::place_popup(window, *rect);
            #[cfg(not(target_os = "macos"))]
            {
                let [x, y, w, h] = *rect;
                let position = _anchor.position(x, y);
                if window.outer_position().ok() != Some(position.to_physical(scale)) {
                    window.set_outer_position(position);
                }
                let size =
                    LogicalSize::new((w - frame_w).max(1) as f64, (h - frame_h).max(1) as f64);
                if window.inner_size() != size.to_physical(scale) {
                    window.set_inner_size(size);
                }
            }
        } else {
            let size = LogicalSize::new(inner.width, f64::from(target));
            if window.inner_size() != size.to_physical(scale) {
                window.set_inner_size(size);
            }
        }
    }
}
