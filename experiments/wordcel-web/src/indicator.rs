use std::time::{Duration, Instant};
use tao::event_loop::ControlFlow;
use wordcel_web::Result;

#[derive(Default)]
pub(super) struct Indicator {
    pub pending: Option<String>,
    panel: Option<native::Panel>,
    until: Option<Instant>,
}

impl Indicator {
    pub fn tick(&mut self, control: &mut ControlFlow) {
        let Some(until) = self.until else { return };
        if Instant::now() >= until {
            if let Some(panel) = &self.panel {
                panel.hide()
            }
            self.until = None;
        } else if matches!(control, ControlFlow::Wait) {
            *control = ControlFlow::WaitUntil(until);
        }
    }
    pub fn show(&mut self, name: &str) -> Result<()> {
        if self.panel.is_none() {
            self.panel = Some(native::Panel::new()?)
        }
        self.panel.as_mut().unwrap().show(name)?;
        self.until = Some(Instant::now() + Duration::from_millis(1200));
        Ok(())
    }
}

fn flip(point: f64, origin: f64, span: f64, size: f64, scale: f64) -> f64 {
    let gap = crate::placement::POPUP_GAP as f64 * scale;
    let end = origin + span - size;
    let position = if point + gap <= end {
        point + gap
    } else {
        point - size - gap
    };
    position.clamp(origin, end.max(origin))
}

#[cfg(windows)]
mod native {
    use super::*;
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{HWND, LPARAM, SIZE, WPARAM},
            Graphics::Gdi::*,
            UI::{HiDpi::SystemParametersInfoForDpi, WindowsAndMessaging::*},
        },
    };

    pub struct Panel {
        window: HWND,
        font: HFONT,
    }
    impl Panel {
        pub fn new() -> Result<Self> {
            // STATIC with centered, single-line text and literal ampersands.
            let window = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                    w!("STATIC"),
                    None,
                    WS_POPUP | WS_BORDER | WINDOW_STYLE(0x0001 | 0x0200 | 0x0080),
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    None,
                    None,
                )?
            };
            let panel = Self {
                window,
                font: HFONT::default(),
            };
            unsafe {
                SetLayeredWindowAttributes(window, Default::default(), 255, LWA_ALPHA)?;
            }
            Ok(panel)
        }
        pub fn hide(&self) {
            unsafe {
                let _ = ShowWindow(self.window, SW_HIDE);
            }
        }
        pub fn show(&mut self, name: &str) -> Result<()> {
            let (screen, point) = crate::scan::Display::pointer()?;
            self.show_at(name, screen, point)
        }
        fn show_at(
            &mut self,
            name: &str,
            screen: crate::scan::Display,
            [x, y]: [i32; 2],
        ) -> Result<()> {
            let [left, top, width, height] = screen.work;
            let scale = screen.scale;
            let px = |n: f64| (n * scale).round() as i32;
            let mut text: Vec<u16> = name.encode_utf16().collect();
            let mut size = SIZE::default();
            unsafe {
                let mut metrics = NONCLIENTMETRICSW {
                    cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
                    ..Default::default()
                };
                SystemParametersInfoForDpi(
                    SPI_GETNONCLIENTMETRICS.0,
                    metrics.cbSize,
                    Some((&mut metrics as *mut NONCLIENTMETRICSW).cast()),
                    Default::default(),
                    px(96.) as u32,
                )?;
                let font = CreateFontIndirectW(&metrics.lfMessageFont);
                if font.is_invalid() {
                    return Err("Missing system font.".into());
                }
                SendMessageW(
                    self.window,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(0)),
                );
                if !self.font.is_invalid() {
                    let _ = DeleteObject(self.font.into());
                }
                self.font = font;
                let dc = GetDC(Some(self.window));
                let old = SelectObject(dc, font.into());
                let measured = GetTextExtentPoint32W(dc, &text, &mut size);
                SelectObject(dc, old);
                ReleaseDC(Some(self.window), dc);
                measured.ok()?;
                text.push(0);
                SetWindowTextW(self.window, PCWSTR(text.as_ptr()))?;
                let w = (size.cx + px(20.)).min(width);
                let h = (size.cy + px(12.)).min(height);
                SetWindowPos(
                    self.window,
                    Some(HWND_TOPMOST),
                    flip(
                        (x + screen.bounds[0]) as f64,
                        left as f64,
                        width as f64,
                        w as f64,
                        scale,
                    )
                    .round() as i32,
                    flip(
                        (y + screen.bounds[1]) as f64,
                        top as f64,
                        height as f64,
                        h as f64,
                        scale,
                    )
                    .round() as i32,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )?;
            }
            Ok(())
        }
    }
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn native_feedback() -> Result<()> {
        unsafe {
            let foreground = GetForegroundWindow();
            let screen = crate::scan::Display {
                bounds: [0, 0, 1200, 900],
                work: [0, 0, 1200, 840],
                scale: 1.5,
                fullscreen: None,
            };
            let mut indicator = Indicator {
                panel: Some(Panel::new()?),
                ..Default::default()
            };
            let panel = indicator.panel.as_mut().unwrap();
            panel.show_at("Japanese", screen, [0, 0])?;
            let first = panel.window;
            panel.show_at("Turkish", screen, [1199, 839])?;
            assert_eq!(indicator.panel.as_ref().unwrap().window, first);
            let mut text = [0u16; 32];
            let n = GetWindowTextW(first, &mut text);
            assert_eq!(String::from_utf16_lossy(&text[..n as usize]), "Turkish");
            assert!(IsWindowVisible(first).as_bool());
            let style = GetWindowLongW(first, GWL_EXSTYLE) as u32;
            assert_eq!(style & WS_EX_TRANSPARENT.0, WS_EX_TRANSPARENT.0);
            assert_eq!(style & WS_EX_NOACTIVATE.0, WS_EX_NOACTIVATE.0);
            assert_eq!(GetForegroundWindow(), foreground);
            let mut rect = Default::default();
            GetWindowRect(first, &mut rect)?;
            let [x, y, w, h] = screen.work;
            assert!(rect.left >= x && rect.right <= x + w && rect.top >= y && rect.bottom <= y + h);
            indicator.until = Some(Instant::now());
            indicator.tick(&mut ControlFlow::Wait);
            assert!(!IsWindowVisible(first).as_bool());
        }
        Ok(())
    }
    impl Drop for Panel {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.window);
                if !self.font.is_invalid() {
                    let _ = DeleteObject(self.font.into());
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use objc2::{rc::Retained, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSBackingStoreType, NSEvent, NSScreen, NSStatusWindowLevel, NSTextField, NSWindow,
        NSWindowCollectionBehavior, NSWindowStyleMask,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::NSString;
    pub struct Panel {
        window: Retained<NSWindow>,
        label: Retained<NSTextField>,
        mtm: MainThreadMarker,
    }
    impl Panel {
        pub fn new() -> Result<Self> {
            let mtm = MainThreadMarker::new().ok_or("Missing UI thread.")?;
            let window = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mtm),
                    CGRect::ZERO,
                    NSWindowStyleMask::Borderless,
                    NSBackingStoreType::Buffered,
                    false,
                )
            };
            unsafe { window.setReleasedWhenClosed(false) };
            window.setIgnoresMouseEvents(true);
            window.setLevel(NSStatusWindowLevel);
            window.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
            let label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
            window
                .contentView()
                .ok_or("Missing content view.")?
                .addSubview(&label);
            Ok(Self { window, label, mtm })
        }
        pub fn hide(&self) {
            self.window.orderOut(None)
        }
        pub fn show(&mut self, name: &str) -> Result<()> {
            let p = NSEvent::mouseLocation();
            let screens = NSScreen::screens(self.mtm);
            let screen = screens
                .iter()
                .find(|s| {
                    let r = s.frame();
                    (r.origin.x..r.origin.x + r.size.width).contains(&p.x)
                        && (r.origin.y..r.origin.y + r.size.height).contains(&p.y)
                })
                .ok_or("Missing screen.")?;
            let frame = screen.visibleFrame();
            self.label.setStringValue(&NSString::from_str(name));
            self.label.sizeToFit();
            let size = self.label.frame().size;
            let w = (size.width + 20.).min(frame.size.width);
            let h = (size.height + 12.).min(frame.size.height);
            let x = flip(p.x, frame.origin.x, frame.size.width, w, 1.);
            let y = -flip(
                -p.y,
                -frame.origin.y - frame.size.height,
                frame.size.height,
                h,
                1.,
            ) - h;
            self.window
                .setFrame_display(CGRect::new(CGPoint::new(x, y), CGSize::new(w, h)), true);
            self.label.setFrameOrigin(CGPoint::new(10., 6.));
            self.window.orderFrontRegardless();
            Ok(())
        }
    }
}

#[test]
fn profile_feedback_stays_inside_work_area() {
    assert_eq!(flip(10., 0., 500., 80., 1.), 25.);
    assert_eq!(flip(499., 0., 500., 80., 1.), 404.);
    assert_eq!(flip(-2., -500., 500., 120., 2.), -152.);
}
