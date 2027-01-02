#[cfg(windows)]
mod copy;
use crate::Message;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;

#[derive(Default)]
pub struct Capture {
    busy: Arc<AtomicBool>,
    pub generation: u64,
}

impl Capture {
    pub fn start(&mut self, _window: &tao::window::Window, proxy: EventLoopProxy<Message>) {
        self.generation += 1;
        let id = self.generation;
        #[cfg(target_os = "macos")]
        if !unsafe { AXIsProcessTrusted() } {
            let _ = proxy.send_event(Message::Selected(
                id,
                String::new(),
                Some("Allow Wordcel in System Settings → Privacy & Security → Accessibility to look up selected text."),
            ));
            return;
        }
        if self.busy.swap(true, Ordering::SeqCst) {
            let _ = proxy.send_event(Message::Selected(id, String::new(), None));
            return;
        }
        let (tx, rx) = mpsc::channel();
        let busy = self.busy.clone();
        #[cfg(windows)]
        let owner = tao::platform::windows::WindowExtWindows::hwnd(_window);
        let timeout = if cfg!(windows) { 250 } else { 450 };
        #[cfg(windows)]
        let source =
            unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize };
        let started = std::time::Instant::now();
        std::thread::spawn(move || {
            #[cfg(windows)]
            let result = selected(windows::Win32::Foundation::HWND(source as _))
                .or_else(|| {
                    copy::read(
                        windows::Win32::Foundation::HWND(source as _),
                        owner,
                        started + Duration::from_millis(timeout),
                    )
                })
                .unwrap_or_default();
            #[cfg(target_os = "macos")]
            let result = selected().unwrap_or_default();
            busy.store(false, Ordering::SeqCst);
            let _ = tx.send(result);
        });
        std::thread::spawn(move || {
            let text = rx
                .recv_timeout(Duration::from_millis(timeout).saturating_sub(started.elapsed()))
                .unwrap_or_default();
            let _ = proxy.send_event(Message::Selected(
                id,
                text.trim().chars().take(2000).collect(),
                None,
            ));
        });
    }
}

#[cfg(windows)]
fn edit_selection(field: windows::Win32::Foundation::HWND) -> Option<String> {
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::*,
    };
    unsafe {
        let mut name = [0u16; 64];
        let length = GetClassNameW(field, &mut name);
        if !String::from_utf16_lossy(&name[..length as usize]).eq_ignore_ascii_case("Edit") {
            return None;
        }
        if GetWindowLongW(field, GWL_STYLE) & ES_PASSWORD != 0 {
            return Some(String::new());
        }
        let message = |id, w, l| {
            let mut value = 0;
            let sent = SendMessageTimeoutW(
                field,
                id,
                WPARAM(w),
                LPARAM(l),
                SMTO_ABORTIFHUNG,
                100,
                Some(&mut value),
            );
            (sent.0 != 0).then_some(value)
        };
        // EM_GETSEL returns UTF-16 offsets packed in the low and high words.
        let offsets = message(0xb0, 0, 0)?;
        if offsets as u32 == u32::MAX {
            return None;
        }
        let start = offsets & 0xffff;
        let end = (offsets >> 16) & 0xffff;
        if end <= start {
            return Some(String::new());
        }
        let mut buffer = vec![0u16; end + 1];
        let length = message(WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize)?;
        if length < end || message(0xb0, 0, 0)? != offsets {
            return None;
        }
        Some(String::from_utf16_lossy(&buffer[start..end]))
    }
}

#[cfg(windows)]
fn selected(source: windows::Win32::Foundation::HWND) -> Option<String> {
    use windows::Win32::{
        System::Com::*,
        UI::{Accessibility::*, WindowsAndMessaging::*},
    };
    unsafe {
        if source.is_invalid() || GetForegroundWindow() != source {
            return None;
        }
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        if let Some(text) = GetGUIThreadInfo(0, &mut info)
            .ok()
            .and_then(|_| edit_selection(info.hwndFocus))
        {
            return (GetForegroundWindow() == source).then_some(text);
        }
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let text = (|| {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            let focused = automation.GetFocusedElement().ok()?;
            if focused.CurrentIsPassword().ok()?.as_bool() {
                return Some(String::new());
            }
            let pattern: IUIAutomationTextPattern =
                focused.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
            let ranges = pattern.GetSelection().ok()?;
            let text = if ranges.Length().ok()? == 0 {
                String::new()
            } else {
                ranges.GetElement(0).ok()?.GetText(4000).ok()?.to_string()
            };
            (GetForegroundWindow() == source).then_some(text)
        })();
        CoUninitialize();
        text
    }
}

#[cfg(target_os = "macos")]
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

#[cfg(target_os = "macos")]
fn selected() -> Option<String> {
    use objc2_core_foundation::{CFRetained, CFString, CFType};
    use std::ptr::NonNull;
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXUIElementCreateSystemWide() -> *mut CFType;
        fn AXUIElementCopyAttributeValue(
            element: *const CFType,
            key: *const CFString,
            out: *mut *mut CFType,
        ) -> i32;
        fn AXUIElementGetTypeID() -> usize;
        fn CFGetTypeID(element: *const CFType) -> usize;
    }
    unsafe fn attribute(element: &CFType, key: &str) -> Option<CFRetained<CFType>> {
        let name = CFString::from_str(key);
        let mut out = std::ptr::null_mut();
        if AXUIElementCopyAttributeValue(element, &*name, &mut out) != 0 {
            return None;
        }
        Some(CFRetained::from_raw(NonNull::new(out)?))
    }
    unsafe {
        let system = CFRetained::from_raw(NonNull::new(AXUIElementCreateSystemWide())?);
        let mut element = attribute(&system, "AXFocusedUIElement")?;
        // A web view may expose the selection on its container rather than the focused leaf.
        for _ in 0..8 {
            if CFGetTypeID(&*element) != AXUIElementGetTypeID() {
                return None;
            }
            let text_attribute = |key| {
                attribute(&element, key)
                    .and_then(|value| value.downcast_ref::<CFString>().map(ToString::to_string))
            };
            if text_attribute("AXSubrole").as_deref() == Some("AXSecureTextField")
                || matches!(
                    text_attribute("AXRole").as_deref(),
                    Some("AXWindow" | "AXApplication")
                )
            {
                return None;
            }
            if let Some(text) =
                text_attribute("AXSelectedText").filter(|text| !text.trim().is_empty())
            {
                return Some(text);
            }
            element = attribute(&element, "AXParent")?;
        }
        None
    }
}

#[cfg(windows)]
#[test]
fn standard_edit_utf16_selection_and_password() -> windows::core::Result<()> {
    use windows::{
        core::w,
        Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::WindowsAndMessaging::*,
        },
    };
    unsafe {
        for (style, expected) in [(0, "ran"), (ES_PASSWORD, "")] {
            let field = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!("😀 ran home"),
                WINDOW_STYLE(style as u32),
                0,
                0,
                200,
                30,
                None,
                None,
                None,
                None,
            )?;
            SendMessageW(field, 0xb1, Some(WPARAM(3)), Some(LPARAM(6)));
            let result = edit_selection(field);
            DestroyWindow(field)?;
            assert_eq!(result.as_deref(), Some(expected));
        }
    }
    Ok(())
}
