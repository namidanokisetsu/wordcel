use block2::RcBlock;
use image::{DynamicImage, RgbaImage};
use objc2::AnyThread;
use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior as Behavior, NSWindowStyleMask as Style};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
};
use serde_json::{json, Value};
use tao::{
    platform::macos::WindowExtMacOS,
    window::{ResizeDirection, Window},
};
use wordcel_web::Result;

mod pointer;
pub(crate) use pointer::{ClickTarget, HoverMotion};

pub const DEFAULT_POPUP_WIDTH: u32 = 360;
pub const MINIMUM_POPUP_WIDTH: u32 = 240;

const STATE: CGEventSourceStateID = CGEventSourceStateID::CombinedSessionState;
pub fn pressed(_win: u16, mac: u16) -> bool {
    CGEventSource::key_state(STATE, mac)
}
pub fn mouse_button(index: u32) -> bool {
    CGEventSource::button_state(STATE, CGMouseButton(index))
}
pub fn left_button() -> bool {
    CGEventSource::button_state(STATE, CGMouseButton::Left)
}

fn open_privacy_settings(pane: &str) {
    if let Err(error) = std::process::Command::new("/usr/bin/open")
        .arg(format!(
            "x-apple.systempreferences:com.apple.preference.security?{pane}"
        ))
        .spawn()
    {
        eprintln!("Open macOS privacy settings: {error}");
    }
}

pub(super) fn screen_capture_permission() -> Result<()> {
    if !CGPreflightScreenCaptureAccess() && !CGRequestScreenCaptureAccess() {
        open_privacy_settings("Privacy_ScreenCapture");
        return Err("Allow Screen Recording for Wordcel in System Settings.".into());
    }
    Ok(())
}

pub fn permissions() -> Result<()> {
    screen_capture_permission()?;
    if !CGPreflightListenEventAccess() && !CGRequestListenEventAccess() {
        open_privacy_settings("Privacy_ListenEvent");
        return Err("Allow Input Monitoring for Wordcel in System Settings.".into());
    }
    Ok(())
}

fn native(window: &Window) -> &NSWindow {
    // Called on the event loop while Tao owns the native window.
    unsafe { &*window.ns_window().cast::<NSWindow>() }
}

pub fn configure(window: &Window) -> (Behavior, Style) {
    let panel = native(window);
    let original = panel.collectionBehavior();
    let mask = panel.styleMask();
    let mut behavior = original
        & !(Behavior::MoveToActiveSpace | Behavior::FullScreenPrimary | Behavior::FullScreenNone);
    behavior |= Behavior::CanJoinAllSpaces | Behavior::FullScreenAuxiliary;
    if objc2::available!(macos = 13.0) {
        behavior &= !(Behavior::Primary | Behavior::Auxiliary);
        behavior |= Behavior::CanJoinAllApplications;
    }
    panel.setStyleMask(mask | Style::NonactivatingPanel);
    panel.setCollectionBehavior(behavior);
    (original, mask)
}

pub fn restore(window: &Window, (behavior, mask): (Behavior, Style)) {
    native(window).setCollectionBehavior(behavior);
    native(window).setStyleMask(mask);
}
pub fn place_search(window: &Window, icon: Option<&objc2_app_kit::NSStatusItem>, size: [u32; 2]) {
    let mtm = objc2::MainThreadMarker::from(native(window));
    let anchor = icon
        .and_then(|item| item.button(mtm))
        .and_then(|button| button.window());
    let Some(screen) = anchor
        .as_ref()
        .and_then(|window| window.screen())
        .or_else(|| objc2_app_kit::NSScreen::mainScreen(mtm))
    else {
        return;
    };
    let area = screen.visibleFrame();
    let w = f64::from(size[0]).min(area.size.width);
    let h = f64::from(size[1]).min(area.size.height);
    let right = area.origin.x + area.size.width;
    let center = anchor.map_or(right, |window| {
        let frame = window.frame();
        frame.origin.x + frame.size.width / 2.
    });
    let left = (center - w / 2.).clamp(area.origin.x, right - w);
    native(window).setFrame_display(
        CGRect::new(
            CGPoint::new(left, area.origin.y + area.size.height - h),
            CGSize::new(w, h),
        ),
        true,
    );
}

fn primary_top() -> f64 {
    // Core Graphics cursor coordinates and AppKit frames both use points.
    // The flip is around the primary screen height in points, even on Retina.
    CGDisplayBounds(CGMainDisplayID()).size.height
}

pub struct PopupResize {
    frame: [f64; 4],
    pointer: [f64; 2],
    edges: [i8; 2],
    minimum_height: u32,
}

impl PopupResize {
    pub fn new(window: &Window, direction: ResizeDirection, minimum_height: u32) -> Self {
        use ResizeDirection::*;
        let edges = match direction {
            North => [0, -1],
            South => [0, 1],
            West => [-1, 0],
            East => [1, 0],
            NorthWest => [-1, -1],
            NorthEast => [1, -1],
            SouthWest => [-1, 1],
            SouthEast => [1, 1],
        };
        let [x, y] = popup_origin(window);
        let size = native(window).frame().size;
        Self {
            frame: [x, y, size.width, size.height],
            pointer: popup_pointer(),
            edges,
            minimum_height,
        }
    }

    fn frame_at(&self, cursor: [f64; 2]) -> [f64; 4] {
        let mut frame = self.frame;
        for (axis, minimum) in [MINIMUM_POPUP_WIDTH, self.minimum_height]
            .into_iter()
            .enumerate()
        {
            let edge = self.edges[axis];
            if edge == 0 {
                continue;
            }
            let delta = cursor[axis] - self.pointer[axis];
            let length = (self.frame[axis + 2] + f64::from(edge) * delta).max(f64::from(minimum));
            if edge < 0 {
                frame[axis] += self.frame[axis + 2] - length;
            }
            frame[axis + 2] = length;
        }
        frame
    }

    pub fn update(&self, window: &Window) -> [Option<u32>; 2] {
        let [x, y, w, h] = self.frame_at(popup_pointer());
        let window = native(window);
        let frame = CGRect::new(CGPoint::new(x, primary_top() - y - h), CGSize::new(w, h));
        if window.frame() != frame {
            window.setFrame_display(frame, true);
        }
        let size = window.frame().size;
        let size = [size.width, size.height].map(|length| length.round() as u32);
        std::array::from_fn(|axis| {
            (size[axis] != self.frame[axis + 2].round() as u32).then_some(size[axis])
        })
    }
}

#[test]
fn narrow_popup_resize_keeps_the_opposite_edge_fixed() {
    let drag = PopupResize {
        frame: [120., 50., 360., 340.],
        pointer: [120., 50.],
        edges: [-1, -1],
        minimum_height: 190,
    };
    assert_eq!(drag.frame_at([160., 70.]), [160., 70., 320., 320.]);
    assert_eq!(drag.frame_at([400., 300.]), [240., 200., 240., 190.]);
}

// Put the leading edge by the pointer. Centering clamps every lookup on
// the leftmost half-popup width to the same horizontal position.
pub fn hover_left(cursor: i64, left: i64, right: i64, width: i64) -> i64 {
    let aligned = if cursor + width <= right {
        cursor
    } else {
        cursor - width
    };
    aligned.clamp(left, right - width)
}

#[test]
fn same_line_lookups_move_near_both_screen_edges() {
    assert_eq!(
        [30, 65, 110].map(|x| hover_left(x, 0, 1440, 360)),
        [30, 65, 110]
    );
    assert_eq!(
        [1260, 1295, 1340].map(|x| hover_left(x, 0, 1440, 360)),
        [900, 935, 980]
    );
}

pub fn popup_origin(window: &Window) -> [f64; 2] {
    let frame = native(window).frame();
    [
        frame.origin.x,
        primary_top() - frame.origin.y - frame.size.height,
    ]
}

pub fn place_popup(window: &Window, [x, y, w, h]: [i64; 4]) {
    native(window).setFrame_display(
        CGRect::new(
            CGPoint::new(x as f64, primary_top() - (y + h) as f64),
            CGSize::new(w as f64, h as f64),
        ),
        true,
    );
}

pub fn popup_pointer() -> [f64; 2] {
    let point = objc2_app_kit::NSEvent::mouseLocation();
    [point.x, primary_top() - point.y]
}

pub fn disable_transitions(window: &Window) {
    let panel = native(window);
    panel.setAnimationBehavior(objc2_app_kit::NSWindowAnimationBehavior::None);
    panel.setHasShadow(false);
}
pub fn visible(window: &Window, show: bool) {
    if show {
        native(window).orderFrontRegardless()
    } else {
        native(window).orderOut(None)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Display {
    id: u32,
    pub bounds: [i32; 4],
}

impl Display {
    pub fn pointer() -> Result<(Self, [i32; 2])> {
        let event = CGEvent::new(None).ok_or("Pointer unavailable.")?;
        let location = CGEvent::location(Some(&event));
        let (mut id, mut count) = (0, 0);
        if unsafe { CGGetDisplaysWithPoint(location, 1, &mut id, &mut count) } != CGError::Success
            || count == 0
        {
            return Err("Display unavailable.".into());
        }
        let screen = Self::monitor(id);
        Ok((
            screen,
            [
                location.x as i32 - screen.bounds[0],
                location.y as i32 - screen.bounds[1],
            ],
        ))
    }
    pub fn from_handle(handle: &tao::monitor::MonitorHandle) -> Result<Self> {
        use tao::platform::macos::MonitorHandleExtMacOS;
        Ok(Self::monitor(handle.native_id()))
    }
    fn monitor(id: u32) -> Self {
        let r = CGDisplayBounds(id);
        let bounds = [
            r.origin.x as i32,
            r.origin.y as i32,
            r.size.width as i32,
            r.size.height as i32,
        ];
        Self { id, bounds }
    }
    pub fn pixel(self, point: [i32; 2], size: [u32; 2]) -> [i32; 2] {
        std::array::from_fn(|i| {
            (point[i] as f64 * size[i] as f64 / self.bounds[i + 2] as f64).round() as i32
        })
    }
    pub fn anchor(self, point: [i32; 2], _vertical: bool) -> Value {
        let [x, y, _, _] = self.bounds;
        json!({"point":[x+point[0],y+point[1]],"area":self.bounds,"origin":[x,y],"scale":1.0,
               "preference":"above","vertical":false,"expand_down":false,"source":null})
    }
    pub fn same_monitor(self, other: Self) -> bool {
        self == other
    }
    pub fn capture(self) -> Result<DynamicImage> {
        if !CGPreflightScreenCaptureAccess() {
            return Err("Screen Recording permission required.".into());
        }
        if objc2::available!(macos = 14.0) {
            return self.screenshot();
        }
        #[allow(deprecated)]
        let image = CGDisplayCreateImage(self.id).ok_or("Display unavailable.")?;
        pixels(&image)
    }
    fn screenshot(self) -> Result<DynamicImage> {
        let (send, recv) = std::sync::mpsc::channel::<std::result::Result<DynamicImage, String>>();
        let content = RcBlock::new(
            move |content: *mut SCShareableContent, _error: *mut NSError| unsafe {
                let Some(display) = content
                    .as_ref()
                    .and_then(|c| c.displays().iter().find(|d| d.displayID() == self.id))
                else {
                    let _ = send.send(Err("Display unavailable.".into()));
                    return;
                };
                let excluded = content
                    .as_ref()
                    .unwrap()
                    .windows()
                    .iter()
                    .filter(|w| {
                        w.owningApplication()
                            .is_some_and(|app| app.processID() as u32 == std::process::id())
                    })
                    .collect::<Vec<_>>();
                let filter = SCContentFilter::initWithDisplay_excludingWindows(
                    SCContentFilter::alloc(),
                    &display,
                    &NSArray::from_retained_slice(&excluded),
                );
                let config = SCStreamConfiguration::new();
                let scale = filter.pointPixelScale() as f64;
                config.setWidth((self.bounds[2] as f64 * scale).round() as usize);
                config.setHeight((self.bounds[3] as f64 * scale).round() as usize);
                config.setShowsCursor(false);
                let result = send.clone();
                let done = RcBlock::new(move |image: *mut CGImage, _error: *mut NSError| {
                    let frame = image
                        .as_ref()
                        .ok_or_else(|| "Screen capture failed.".to_owned())
                        .and_then(|img| pixels(img).map_err(|e| e.to_string()));
                    let _ = result.send(frame);
                });
                SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
                    &filter,
                    &config,
                    Some(&done),
                );
            },
        );
        unsafe {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(false,true,&content)
        };
        Ok(recv.recv_timeout(std::time::Duration::from_secs(8))??)
    }
}

fn pixels(image: &CGImage) -> Result<DynamicImage> {
    let w = CGImage::width(Some(image));
    let h = CGImage::height(Some(image));
    let mut rgba = RgbaImage::new(w.try_into()?, h.try_into()?);
    let space = CGColorSpace::new_device_rgb().ok_or("Missing color space.")?;
    // The bitmap context must be released before its borrowed backing buffer.
    let context = unsafe {
        CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            w,
            h,
            8,
            w * 4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }
    .ok_or("Cannot allocate screen bitmap.")?;
    let rect = CGRect::new(CGPoint::new(0., 0.), CGSize::new(w as f64, h as f64));
    CGContext::draw_image(Some(&context), rect, Some(image));
    drop(context);
    Ok(DynamicImage::ImageRgba8(rgba))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retina_pointer_uses_the_captured_pixel_dimensions() {
        let display = Display {
            id: 1,
            bounds: [-1440, -200, 1440, 900],
        };
        assert_eq!(display.pixel([112, 125], [2880, 1800]), [224, 250]);
        assert_eq!(display.pixel([112, 125], [1440, 900]), [112, 125]);
        assert_eq!(
            display.anchor([112, 125], false)["point"],
            json!([-1328, -75])
        );
    }
}

pub fn exclude(_window: &Window, _enabled: bool) -> bool {
    objc2::available!(macos = 14.0)
}
