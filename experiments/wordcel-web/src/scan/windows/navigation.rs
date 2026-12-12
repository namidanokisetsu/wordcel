use windows::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

#[derive(Default)]
pub struct Navigation {
    owner: isize,
    keys: Vec<i32>,
}

fn foreground() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

impl Navigation {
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

    pub fn poll(&mut self, mut scroll: impl FnMut(i32)) {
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
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool() {
            let code = msg.wParam.0 as i32;
            if self.keys.contains(&code) && self.owner == foreground() {
                scroll(code)
            }
        }
    }
}
impl Drop for Navigation {
    fn drop(&mut self) {
        self.clear()
    }
}
