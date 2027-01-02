use objc2_core_foundation::{kCFRunLoopCommonModes, CFMachPort, CFRetained, CFRunLoop};
use objc2_core_graphics::{
    CGEvent, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy,
    CGEventType,
};
use std::{cell::RefCell, ffi::c_void, ptr::NonNull};

thread_local! {
    static CLICK: RefCell<Click> = RefCell::default();
}

#[derive(Default)]
struct Click {
    tap: Option<CFRetained<CFMachPort>>,
    pin: Option<Box<dyn Fn() -> bool>>,
    captured: bool,
}

impl Click {
    fn handle(&mut self, kind: CGEventType) -> bool {
        match kind {
            CGEventType::LeftMouseDown => {
                self.captured = self.pin.as_ref().is_some_and(|pin| pin());
                if self.captured {
                    self.pin = None;
                }
                self.captured
            }
            CGEventType::LeftMouseDragged => self.captured,
            CGEventType::LeftMouseUp => std::mem::take(&mut self.captured),
            CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                self.captured = false;
                if let Some(tap) = &self.tap {
                    CGEvent::tap_enable(tap, true);
                }
                false
            }
            _ => false,
        }
    }
}

unsafe extern "C-unwind" fn mouse(
    _: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    _: *mut c_void,
) -> *mut CGEvent {
    if CLICK.with_borrow_mut(|click| click.handle(kind)) {
        std::ptr::null_mut()
    } else {
        event.as_ptr()
    }
}

pub fn arm(pin: impl Fn() -> bool + 'static) -> bool {
    CLICK.with_borrow_mut(|click| {
        if click.tap.is_none() {
            let mask = (1 << CGEventType::LeftMouseDown.0)
                | (1 << CGEventType::LeftMouseUp.0)
                | (1 << CGEventType::LeftMouseDragged.0);
            let tap = unsafe {
                CGEvent::tap_create(
                    CGEventTapLocation::SessionEventTap,
                    CGEventTapPlacement::HeadInsertEventTap,
                    CGEventTapOptions::Default,
                    mask,
                    Some(mouse),
                    std::ptr::null_mut(),
                )
            };
            let Some(tap) = tap else { return false };
            let Some(run_loop) = CFRunLoop::current() else {
                tap.invalidate();
                return false;
            };
            let Some(source) = CFMachPort::new_run_loop_source(None, Some(&tap), 0) else {
                tap.invalidate();
                return false;
            };
            run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
            click.tap = Some(tap);
        }
        click.pin = Some(Box::new(pin));
        true
    })
}

pub fn disarm() {
    CLICK.with_borrow_mut(|click| click.pin = None);
}

#[test]
fn consume_only_the_pin_gesture() {
    let mut click = Click::default();
    assert!(!click.handle(CGEventType::LeftMouseDown));
    click.pin = Some(Box::new(|| true));
    assert!(click.handle(CGEventType::LeftMouseDown));
    assert!(click.handle(CGEventType::LeftMouseDragged));
    assert!(click.handle(CGEventType::LeftMouseUp));
    assert!(!click.handle(CGEventType::LeftMouseUp));
    assert!(!click.handle(CGEventType::LeftMouseDown));
}
