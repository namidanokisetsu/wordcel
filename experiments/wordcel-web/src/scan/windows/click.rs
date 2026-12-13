use std::cell::RefCell;
use windows::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    UI::WindowsAndMessaging::*,
};

// Low-level mouse callbacks run on the installing thread (Tao's message loop).
thread_local! {
    static CLICK: RefCell<Click> = RefCell::default();
}

#[derive(Default)]
struct Click {
    hook: Option<HHOOK>,
    pin: Option<Box<dyn Fn() -> bool>>,
    captured: bool,
}

impl Click {
    fn handle(&mut self, message: u32) -> bool {
        match message {
            WM_LBUTTONDOWN => {
                self.captured = self.pin.as_ref().is_some_and(|pin| pin());
                if self.captured {
                    self.pin = None;
                }
                self.captured
            }
            WM_LBUTTONUP => std::mem::take(&mut self.captured),
            _ => false,
        }
    }

    fn detach_if_idle(&mut self) {
        // The popup may close before the matching button-up.
        if self.pin.is_none() && !self.captured {
            if let Some(hook) = self.hook.take() {
                unsafe {
                    let _ = UnhookWindowsHookEx(hook);
                }
            }
        }
    }
}

unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let message = w.0 as u32;
    if code == HC_ACTION as i32 && matches!(message, WM_LBUTTONDOWN | WM_LBUTTONUP) {
        let consumed = CLICK.with_borrow_mut(|click| {
            let consumed = click.handle(message);
            click.detach_if_idle();
            consumed
        });
        if consumed {
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, w, l)
}

pub fn arm(pin: impl Fn() -> bool + 'static) {
    CLICK.with_borrow_mut(|click| {
        if click.hook.is_none() {
            match unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0) } {
                Ok(hook) => click.hook = Some(hook),
                Err(e) => {
                    eprintln!("Mouse pin unavailable: {e}");
                    return;
                }
            }
        }
        click.pin = Some(Box::new(pin));
    });
}

pub fn disarm() {
    CLICK.with_borrow_mut(|click| {
        click.pin = None;
        click.detach_if_idle();
    });
}

#[test]
fn consume_only_the_pin_press_and_its_release() {
    let mut click = Click::default();
    assert!(!click.handle(WM_LBUTTONDOWN));
    click.pin = Some(Box::new(|| true));
    assert!(!click.handle(WM_LBUTTONUP));
    assert!(!click.handle(WM_RBUTTONDOWN));
    assert!(click.handle(WM_LBUTTONDOWN));
    assert!(click.pin.is_none());
    assert!(!click.handle(WM_MOUSEMOVE));
    assert!(click.handle(WM_LBUTTONUP));
    assert!(!click.handle(WM_LBUTTONUP));
    click.pin = Some(Box::new(|| false));
    assert!(!click.handle(WM_LBUTTONDOWN));
    assert!(!click.handle(WM_LBUTTONUP));
}
