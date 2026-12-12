use windows::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

#[derive(Default)]
pub struct Navigation {
    owner: isize,
    keys: Vec<i32>,
    reserved: Vec<u16>,
    presses: Vec<u16>,
}

fn foreground() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

impl Navigation {
    pub fn reserve(&mut self, keys: &[u16]) -> bool {
        if keys.is_empty() {
            return true;
        }
        if super::fullscreen_owner().is_none() {
            self.release();
        } else if self.reserved.is_empty() {
            for &key in keys {
                if unsafe { RegisterHotKey(None, key.into(), MOD_NOREPEAT, key.into()) }.is_err() {
                    self.release();
                    return false;
                }
                self.reserved.push(key);
            }
        }
        true
    }

    fn release(&mut self) {
        for key in self.reserved.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(None, key.into());
            }
        }
    }

    pub fn remember(&mut self) {
        self.clear();
        self.owner = foreground();
    }

    pub fn clear(&mut self) {
        for key in self.keys.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(None, key);
            }
        }
    }

    pub fn poll(&mut self, enabled: bool, mut scroll: impl FnMut(i32)) {
        if enabled {
            self.register();
        } else {
            self.clear();
        }
        self.presses.clear();
        if self.keys.is_empty() && self.reserved.is_empty() {
            return;
        }
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool() {
            let code = msg.wParam.0 as i32;
            if self.keys.contains(&code) && self.owner == foreground() {
                scroll(code)
            } else if self.reserved.contains(&(code as u16)) {
                self.presses.push(code as u16);
            }
        }
    }

    // WM_HOTKEY preserves taps shorter than the keyboard polling interval.
    pub fn edge(&self, code: Option<u16>, polled: bool) -> bool {
        match code {
            // RegisterHotKey without modifiers misses Shift+F9 during a Shift hold.
            Some(key) if self.reserved.contains(&key) => polled || self.presses.contains(&key),
            _ => polled,
        }
    }

    fn register(&mut self) {
        if self.owner == 0 || self.owner != foreground() {
            self.clear();
            self.owner = 0;
            return;
        }
        if self.keys.is_empty() {
            for code in [VK_PRIOR, VK_NEXT, VK_HOME, VK_END, VK_UP, VK_DOWN] {
                let key = i32::from(code.0);
                if unsafe { RegisterHotKey(None, key, HOT_KEY_MODIFIERS(0), key as u32) }.is_ok() {
                    self.keys.push(key)
                }
            }
            if self.keys.is_empty() {
                self.owner = 0;
            }
        }
    }
}
impl Drop for Navigation {
    fn drop(&mut self) {
        self.release();
        self.clear()
    }
}
