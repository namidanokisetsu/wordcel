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
    pub fn start(&mut self, proxy: EventLoopProxy<Message>) {
        self.generation += 1;
        let id = self.generation;
        if self.busy.swap(true, Ordering::SeqCst) {
            let _ = proxy.send_event(Message::Selected(id, String::new()));
            return;
        }
        let (tx, rx) = mpsc::channel();
        let busy = self.busy.clone();
        std::thread::spawn(move || {
            let result = selected().unwrap_or_default();
            busy.store(false, Ordering::SeqCst);
            let _ = tx.send(result);
        });
        std::thread::spawn(move || {
            let text = rx
                .recv_timeout(Duration::from_millis(450))
                .unwrap_or_default();
            let _ = proxy.send_event(Message::Selected(
                id,
                text.trim().chars().take(2000).collect(),
            ));
        });
    }
}

#[cfg(windows)]
fn selected() -> Option<String> {
    use windows::Win32::{
        System::Com::*,
        UI::{Accessibility::*, WindowsAndMessaging::*},
    };
    unsafe {
        let source = GetForegroundWindow();
        if source.is_invalid() {
            return None;
        }
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let text = (|| {
            let automation: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            let focused = automation.GetFocusedElement().ok()?;
            if focused.CurrentIsPassword().ok()?.as_bool() {
                return None;
            }
            let pattern: IUIAutomationTextPattern =
                focused.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
            let ranges = pattern.GetSelection().ok()?;
            if ranges.Length().ok()? == 0 {
                return None;
            }
            let text = ranges.GetElement(0).ok()?.GetText(4000).ok()?.to_string();
            (GetForegroundWindow() == source).then_some(text)
        })();
        CoUninitialize();
        text
    }
}

#[cfg(target_os = "macos")]
fn selected() -> Option<String> {
    use objc2_core_foundation::{CFRetained, CFString, CFType};
    use std::ptr::NonNull;
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> bool;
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
        if !AXIsProcessTrusted() {
            return None;
        }
        let system = CFRetained::from_raw(NonNull::new(AXUIElementCreateSystemWide())?);
        let focused = attribute(&system, "AXFocusedUIElement")?;
        if CFGetTypeID(&*focused) != AXUIElementGetTypeID() {
            return None;
        }
        if attribute(&focused, "AXSubrole")
            .and_then(|v| v.downcast_ref::<CFString>().map(ToString::to_string))
            .as_deref()
            == Some("AXSecureTextField")
        {
            return None;
        }
        let text = attribute(&focused, "AXSelectedText")?;
        Some(text.downcast_ref::<CFString>()?.to_string())
    }
}
