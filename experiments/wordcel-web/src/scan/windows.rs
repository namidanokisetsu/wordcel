pub mod click;
mod duplication;
pub mod navigation;
use image::{DynamicImage, RgbaImage};
use serde_json::{json, Value};
use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::*,
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::GetCursorPos,
    },
};
use wordcel_web::Result;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    pub bounds: [i32; 4],
    pub fullscreen: Option<isize>,
    pub work: [i32; 4],
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaptureSource {
    Desktop,
    Duplicated,
    MaskedDuplication,
}

pub fn fullscreen_owner() -> Option<isize> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindowRect,
    };
    unsafe {
        let window = GetForegroundWindow();
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
        let mut rect = windows::Win32::Foundation::RECT::default();
        GetWindowRect(window, &mut rect).ok()?;
        let coords = |r: windows::Win32::Foundation::RECT| [r.left, r.top, r.right, r.bottom];
        fullscreen(
            window.0 as isize,
            GetDesktopWindow().0 as isize,
            GetShellWindow().0 as isize,
            Some(coords(rect)),
            coords(info.rcMonitor),
        )
    }
}

fn fullscreen(
    foreground: isize,
    desktop: isize,
    shell: isize,
    rect: Option<[i32; 4]>,
    bounds: [i32; 4],
) -> Option<isize> {
    (foreground != 0 && foreground != desktop && foreground != shell && rect == Some(bounds))
        .then_some(foreground)
}

impl Display {
    pub fn pointer() -> Result<(Self, [i32; 2])> {
        unsafe {
            let mut cursor = POINT::default();
            GetCursorPos(&mut cursor)?;
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let screen = Self::monitor(monitor)?;
            Ok((
                screen,
                [cursor.x - screen.bounds[0], cursor.y - screen.bounds[1]],
            ))
        }
    }

    pub fn from_handle(handle: &tao::monitor::MonitorHandle) -> Result<Self> {
        use tao::platform::windows::MonitorHandleExtWindows;
        Self::monitor(HMONITOR(handle.hmonitor() as *mut _))
    }

    fn monitor(monitor: HMONITOR) -> Result<Self> {
        unsafe {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut info).ok()?;
            let mut dpi = 0;
            let mut y = 0;
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut y)?;
            let rect = |r: windows::Win32::Foundation::RECT| {
                [r.left, r.top, r.right - r.left, r.bottom - r.top]
            };
            use windows::Win32::UI::WindowsAndMessaging::{
                GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindowRect,
            };
            let foreground = GetForegroundWindow();
            let mut window = windows::Win32::Foundation::RECT::default();
            let bounds = GetWindowRect(foreground, &mut window)
                .ok()
                .map(|_| rect(window));
            let screen = Self {
                fullscreen: fullscreen(
                    foreground.0 as isize,
                    GetDesktopWindow().0 as isize,
                    GetShellWindow().0 as isize,
                    bounds,
                    rect(info.rcMonitor),
                ),
                bounds: rect(info.rcMonitor),
                work: rect(info.rcWork),
                scale: dpi as f64 / 96.,
            };
            Ok(screen)
        }
    }

    pub fn anchor(&self, point: [i32; 2], vertical: bool) -> Value {
        let [x, y, _, _] = self.bounds;
        let [a, b, w, h] = if self.fullscreen.is_some() {
            self.bounds
        } else {
            self.work
        };
        let logical = |n: i32| (n as f64 / self.scale).round() as i32;
        json!({"point":[x+logical(point[0]),y+logical(point[1])],
            "area":[x+logical(a-x),y+logical(b-y),logical(w),logical(h)],
            "origin":[x,y],"scale":self.scale,"preference":"more_room","vertical":vertical,
            "expand_down":false,"source":null})
    }

    pub fn same_monitor(self, other: Self) -> bool {
        self.bounds == other.bounds && self.scale == other.scale
    }
    pub fn capture_region(&self, [x, y, w, h]: [u32; 4]) -> Result<DynamicImage> {
        self.capture_rect([
            self.bounds[0] + x as i32,
            self.bounds[1] + y as i32,
            w as i32,
            h as i32,
        ])
    }
    pub fn capture(&self) -> Result<DynamicImage> {
        self.capture_for_scan().map(|(image, _)| image)
    }
    pub(super) fn capture_for_scan(&self) -> Result<(DynamicImage, CaptureSource)> {
        if self.fullscreen.is_some() {
            match duplication::capture(self.bounds) {
                Ok((image, true)) => return Ok((image, CaptureSource::Duplicated)),
                Ok((image, false)) => return Ok((image, CaptureSource::MaskedDuplication)),
                Err(error) => eprintln!("Desktop duplication unavailable: {error}"),
            }
        }
        Ok((self.capture_rect(self.bounds)?, CaptureSource::Desktop))
    }
    pub(super) fn desktop_pixels(&self) -> Result<DynamicImage> {
        self.capture_rect(self.bounds)
    }
    fn capture_rect(&self, rect: [i32; 4]) -> Result<DynamicImage> {
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("Screen unavailable.".into());
            }
            let pixels = copy(screen, rect);
            ReleaseDC(None, screen);
            pixels
        }
    }
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut std::ffi::c_void,
}

impl Surface {
    fn new(source: HDC, width: i32, height: i32) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut pixels = std::ptr::null_mut();
            let bitmap =
                CreateDIBSection(Some(source), &info, DIB_RGB_COLORS, &mut pixels, None, 0)?;
            let dc = CreateCompatibleDC(Some(source));
            if dc.is_invalid() {
                let _ = DeleteObject(bitmap.into());
                return Err("Cannot allocate capture surface.".into());
            }
            let previous = SelectObject(dc, bitmap.into());
            let surface = Self {
                dc,
                bitmap,
                previous,
                pixels,
            };
            if previous.is_invalid() || pixels.is_null() {
                return Err("Cannot select capture bitmap.".into());
            }
            Ok(surface)
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_invalid() {
                SelectObject(self.dc, self.previous);
            }
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

fn copy(source: HDC, [x, y, w, h]: [i32; 4]) -> Result<DynamicImage> {
    if w <= 0 || h <= 0 {
        return Err("Invalid capture size.".into());
    }
    let len = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
        .filter(|n| *n <= isize::MAX as usize)
        .ok_or("Capture too large.")?;
    let surface = Surface::new(source, w, h)?;
    let mut pixels = unsafe {
        BitBlt(
            surface.dc,
            0,
            0,
            w,
            h,
            Some(source),
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        )?;
        GdiFlush().ok()?;
        // A 32-bit top-down DIB has exactly four bytes per pixel and no row padding.
        std::slice::from_raw_parts(surface.pixels.cast::<u8>(), len).to_vec()
    };
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    Ok(DynamicImage::ImageRgba8(
        RgbaImage::from_raw(w as u32, h as u32, pixels).ok_or("Invalid capture buffer.")?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fullscreen_matches_reference_monitor_bounds() {
        let bounds = [-2560, 0, 2560, 1440];
        assert_eq!(fullscreen(42, 1, 2, Some(bounds), bounds), Some(42));
        for other in [
            None,
            Some([-2560, 0, 2560, 1400]),
            Some([-2568, -8, 2576, 1456]),
        ] {
            assert_eq!(fullscreen(42, 1, 2, other, bounds), None)
        }
        for fg in [0, 1, 2] {
            assert_eq!(fullscreen(fg, 1, 2, Some(bounds), bounds), None)
        }
    }
    #[test]
    fn crop_dimensions_channels_and_origin() -> Result<()> {
        unsafe {
            let dc = GetDC(None);
            let surface = Surface::new(dc, 8, 6);
            ReleaseDC(None, dc);
            let src = surface?;
            SetPixel(
                src.dc,
                3,
                2,
                windows::Win32::Foundation::COLORREF(0x00332211),
            );
            SetPixel(
                src.dc,
                5,
                3,
                windows::Win32::Foundation::COLORREF(0x00665544),
            );
            let out = copy(src.dc, [3, 2, 3, 2])?.into_rgba8();
            assert_eq!(out[(0, 0)].0, [17, 34, 51, 255]);
            assert_eq!(out[(2, 1)].0, [68, 85, 102, 255]);
        }
        let display = Display {
            fullscreen: None,
            bounds: [-1920, 0, 1920, 1080],
            work: [-1920, 0, 1920, 1050],
            scale: 1.5,
        };
        let anchor = display.anchor([150, 300], false);
        assert_eq!(anchor["point"], json!([-1820, 200]));
        assert_eq!(anchor["area"], json!([-1920, 0, 1280, 700]));
        Ok(())
    }
}

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
pub fn pressed(win: u16, _mac: u16) -> bool {
    unsafe { GetAsyncKeyState(win.into()) < 0 }
}
pub fn mouse_button(index: u32) -> bool {
    let code = match index {
        2 => 4,
        3 => 5,
        4 => 6,
        _ => return false,
    };
    unsafe { GetAsyncKeyState(code) < 0 }
}
pub fn left_button() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 }
}
impl Display {
    pub fn pixel(self, point: [i32; 2], _size: [u32; 2]) -> [i32; 2] {
        point
    }
}
pub fn place_search(window: &tao::window::Window, icon: Option<tray_icon::Rect>, size: [u32; 2]) {
    use tao::dpi::{PhysicalPosition, PhysicalSize};
    let center = icon.filter(|r| r.size.width > 0).map(|r| POINT {
        x: (r.position.x + f64::from(r.size.width) / 2.).round() as i32,
        y: (r.position.y + f64::from(r.size.height) / 2.).round() as i32,
    });
    let screen = match center {
        Some(point) => {
            Display::monitor(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) })
        }
        None => Display::pointer().map(|(screen, _)| screen),
    };
    let Ok(screen) = screen else { return };
    let [x, y, w, h] = screen.work;
    let width = ((size[0] as f64 * screen.scale).round() as i32).min(w);
    let height = ((size[1] as f64 * screen.scale).round() as i32).min(h);
    let left = (center.map_or(x + w, |p| p.x) - width / 2).clamp(x, x + w - width);
    window.set_outer_position(PhysicalPosition::new(left, y + h - height));
    window.set_inner_size(PhysicalSize::new(width as u32, height as u32));
}

pub fn disable_transitions(window: &tao::window::Window) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED},
    };
    let disabled = 1i32;
    unsafe {
        if let Err(e) = DwmSetWindowAttribute(
            HWND(window.hwnd() as _),
            DWMWA_TRANSITIONS_FORCEDISABLED,
            std::ptr::from_ref(&disabled).cast(),
            size_of::<i32>() as u32,
        ) {
            eprintln!("Window transitions: {e}");
        }
    }
}

pub fn visible(window: &tao::window::Window, show: bool) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    let hwnd = HWND(window.hwnd() as _);
    if !show {
        click::disarm();
    }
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

pub fn focusable(window: &tao::window::Window, enabled: bool) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    let hwnd = HWND(window.hwnd() as _);
    // The scan overlay is shown without changing Tao's visibility flag. Updating
    // Tao's focusable flag here would replay its hidden state on the visible HWND.
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let mask = WS_EX_NOACTIVATE.0;
        let next = if enabled { style & !mask } else { style | mask };
        if next != style {
            SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
        }
    }
}

pub fn focus_overlay(window: &tao::window::Window) {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::SetForegroundWindow};
    unsafe {
        let _ = SetForegroundWindow(HWND(window.hwnd() as _));
    }
}

#[test]
fn pin_focusability_keeps_the_native_preview_visible() -> wordcel_web::Result<()> {
    use tao::{
        dpi::PhysicalPosition,
        event_loop::EventLoopBuilder,
        platform::windows::EventLoopBuilderExtWindows,
        window::WindowBuilder,
    };

    let event_loop = EventLoopBuilder::new().with_any_thread(true).build();
    let window = WindowBuilder::new()
        .with_visible(false)
        .with_position(PhysicalPosition::new(-32000, -32000))
        .build(&event_loop)?;
    window.set_focusable(false);
    visible(&window, true);
    let bounds = (window.outer_position()?, window.outer_size());
    assert!(window.is_visible());

    focusable(&window, true);
    assert!(window.is_visible());
    assert_eq!(bounds, (window.outer_position()?, window.outer_size()));
    Ok(())
}

pub fn exclude(window: &tao::window::Window, enabled: bool) -> bool {
    use tao::platform::windows::WindowExtWindows;
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    unsafe {
        SetWindowDisplayAffinity(
            HWND(window.hwnd() as _),
            if enabled {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            },
        )
        .is_ok()
    }
}
