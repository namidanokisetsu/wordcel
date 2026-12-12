use crate::scan::{left_button, Display};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Gestures {
    down: bool,
    start: Option<[i32; 2]>,
    last: Option<(Instant, [i32; 2])>,
    due: Option<Instant>,
}

pub enum Action {
    Press,
    Read,
}

fn distance(a: [i32; 2], b: [i32; 2]) -> u32 {
    a[0].abs_diff(b[0]).saturating_add(a[1].abs_diff(b[1]))
}

fn interval() -> Duration {
    #[cfg(windows)]
    unsafe {
        Duration::from_millis(
            windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() as u64,
        )
    }
    #[cfg(target_os = "macos")]
    unsafe {
        Duration::from_secs_f64(objc2::msg_send![
            objc2::class!(NSEvent),
            doubleClickInterval
        ])
    }
}

impl Gestures {
    pub fn poll(&mut self, eligible: impl Fn() -> bool) -> Option<Action> {
        let now = Instant::now();
        let down = left_button();
        if down != self.down {
            self.down = down;
            self.due = None;
            if !eligible() {
                self.start = None;
                self.last = None;
                return None;
            }
            let (screen, [x, y]) = Display::pointer().ok()?;
            let point = [screen.bounds[0] + x, screen.bounds[1] + y];
            if down {
                self.start = Some(point);
                return Some(Action::Press);
            }
            self.release(now, point, interval());
        }
        if self.due.is_some_and(|time| now >= time) {
            self.due = None;
            return eligible().then_some(Action::Read);
        }
        None
    }

    fn release(&mut self, now: Instant, point: [i32; 2], interval: Duration) {
        let Some(start) = self.start.take() else {
            return;
        };
        let double = self.last.is_some_and(|(time, prev)| {
            now.duration_since(time) <= interval && distance(prev, point) < 8
        });
        if double || distance(start, point) >= 8 {
            self.last = None;
            self.due = Some(now + Duration::from_millis(60));
        } else {
            self.last = Some((now, point));
        }
    }
}

#[test]
fn only_drags_and_nearby_double_clicks_schedule_selection() {
    let now = Instant::now();
    for (first, second, expected) in [
        ([5, 2], None, false),
        ([5, 3], None, true),
        ([0, 0], Some([7, 0]), true),
        ([0, 0], Some([8, 0]), false),
    ] {
        let mut g = Gestures {
            start: Some([0, 0]),
            ..Default::default()
        };
        g.release(now, first, Duration::from_millis(400));
        if let Some(point) = second {
            g.start = Some(point);
            g.release(now, point, Duration::from_millis(400));
        }
        assert_eq!(g.due.is_some(), expected);
    }
}
