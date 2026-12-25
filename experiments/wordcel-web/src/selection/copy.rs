use clipboard_win::{raw, Clipboard};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::HWND,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

fn process(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    }
}

// Explicit shortcuts only. Some document views expose Copy but no UIA text pattern.
pub(super) fn read(source: HWND, owner: isize, deadline: Instant) -> Option<String> {
    let foreground = || unsafe { GetForegroundWindow() == source };
    if source.is_invalid() || !foreground() {
        return None;
    }
    let mut name = [0; 128];
    let len = unsafe { GetClassNameW(source, &mut name) };
    if matches!(
        String::from_utf16_lossy(&name[..len as usize]).as_str(),
        "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS"
    ) {
        return None;
    }
    while [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_C]
        .iter()
        .any(|k| unsafe { GetAsyncKeyState(k.0 as i32) < 0 })
    {
        if Instant::now() >= deadline || !foreground() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let open = || Clipboard::new_for(owner as _).ok();
    let mut saved = Vec::new();
    let sequence;
    {
        let _lock = open()?;
        for format in raw::EnumFormats::new() {
            // GDI handles cannot be restored as global memory. DIB carries the bitmap.
            match format {
                2 => continue,
                3 | 9 | 14 | 0x80..=0x3ff => return None,
                _ => {}
            }
            let mut data = Vec::new();
            if raw::get_vec(format, &mut data).ok()? == 0 {
                return None;
            }
            saved.push((format, data));
        }
        if saved.is_empty() && raw::EnumFormats::new().next().is_some() {
            return None;
        }
        sequence = raw::seq_num();
    }
    if !foreground() || Instant::now() >= deadline || raw::seq_num() != sequence {
        return None;
    }
    let keys = [
        key(VK_CONTROL, false),
        key(VK_C, false),
        key(VK_C, true),
        key(VK_CONTROL, true),
    ];
    if unsafe { SendInput(&keys, std::mem::size_of::<INPUT>() as i32) } != 4 {
        return None;
    }
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(Duration::from_millis(10).min(remaining));
        if raw::seq_num() == sequence {
            continue;
        }
        let Some(_lock) = open() else { continue };
        if process(HWND(raw::get_owner()?.as_ptr())) != process(source) {
            return None;
        }
        let mut bytes = Vec::new();
        let text = raw::get_string(&mut bytes)
            .ok()
            .and_then(|_| String::from_utf8(bytes).ok());
        raw::empty().ok()?;
        for (format, data) in saved {
            let _ = raw::set_without_clear(format, &data);
        }
        return text.filter(|_| foreground());
    }
    None
}
