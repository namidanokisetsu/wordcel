//! Place an OCR preview in logical coordinates, reserving room for pinning.

pub(crate) const POPUP_GAP: i64 = 15;
const TEXT_BLOCK_GAP: i64 = 8;

pub struct Placement<'a> {
    pub point: [i64; 2],
    pub area: [i64; 4],
    pub source: Option<[i64; 4]>,
    pub preference: &'a str,
    pub vertical: bool,
    pub expand_down: bool,
}

fn qt_rect([x, y, w, h]: [i64; 4]) -> bool {
    [x, y, w, h].iter().all(|n| i32::try_from(*n).is_ok())
        && w > 0
        && h > 0
        && x + w - 1 <= i64::from(i32::MAX)
        && y + h - 1 <= i64::from(i32::MAX)
}

impl Placement<'_> {
    fn edges(&self, axis: usize) -> (i64, i64, i64) {
        let start = self.area[axis];
        let end = start + self.area[axis + 2];
        self.source
            .and_then(|source| {
                let near = source[axis];
                let far = near + source[axis + 2];
                (near > start + TEXT_BLOCK_GAP || far < end - TEXT_BLOCK_GAP).then_some((
                    near,
                    far,
                    TEXT_BLOCK_GAP,
                ))
            })
            .unwrap_or((self.point[axis], self.point[axis], POPUP_GAP))
    }

    pub fn geometry(&self, requested: [i64; 2], expanded: [i64; 2]) -> Option<[i64; 4]> {
        if !qt_rect(self.area)
            || self.source.is_some_and(|rect| !qt_rect(rect))
            || self.point.iter().any(|n| i32::try_from(*n).is_err())
            || requested
                .iter()
                .chain(&expanded)
                .any(|n| *n <= 0 || i32::try_from(*n).is_err())
        {
            return None;
        }
        let [left, top, aw, ah] = self.area;
        let [px, py] = self.point;
        let axis = usize::from(!self.vertical);
        let start = self.area[axis];
        let end = start + self.area[axis + 2];
        let (near, far, gap) = self.edges(axis);
        let before = (near - gap - start).max(0);
        let after = (end - far - gap).max(0);
        let use_after = match (self.vertical, self.preference) {
            (true, "right") | (false, "below") if after >= expanded[axis] => true,
            (true, "left") | (false, "above") if before >= expanded[axis] => false,
            _ => after >= before,
        };
        let room = if use_after { after } else { before }.max(1);
        let mut size = [requested[0].min(aw), requested[1].min(ah)];
        size[axis] = size[axis].min(room);
        let [w, h] = size;
        let reserved = if self.expand_down {
            h.max(expanded[1])
                .min(if self.vertical { ah } else { room })
        } else {
            h
        };

        let (x, y) = if self.vertical {
            (
                if use_after { far + gap } else { near - gap - w },
                (py as f64 - reserved as f64 / 2.0) as i64,
            )
        } else {
            // Match Qt's interpolation order, including truncation at negative monitor origins.
            let half = aw as f64 / 2.0;
            let at = (px - left) as f64;
            let center = px as f64 - w as f64 / 2.0;
            let (a, b, ratio) = if at < half {
                ((px + POPUP_GAP) as f64, center, at / half)
            } else {
                (center, (px - w - POPUP_GAP) as f64, (at - half) / half)
            };
            (
                (a * (1.0 - ratio) + b * ratio) as i64,
                if use_after {
                    far + gap
                } else {
                    near - gap - reserved
                },
            )
        };
        // Qt bounds the reserved vertical placement before fitting the smaller preview.
        let y_limit = if self.vertical { reserved } else { h };
        Some([
            x.clamp(left, left + aw - w),
            y.clamp(top, top + ah - y_limit),
            w,
            h,
        ])
    }

    pub fn resized(&self, previous: [i64; 4], requested: [i64; 2]) -> [i64; 4] {
        let [left, top, aw, ah] = self.area;
        let [mut x, mut y, pw, ph] = previous;
        let (right, bottom) = (x + pw, y + ph);
        let mut w = requested[0].min(aw);
        let mut h = requested[1].min(ah);
        if self.vertical {
            if right <= self.point[0] {
                w = w.min(right - left);
                x = right - w;
            } else {
                w = w.min(left + aw - x);
            }
            if self.expand_down {
                h = h.min(top + ah - y);
            }
        } else if bottom <= self.point[1] {
            if self.expand_down {
                let (near, _, gap) = self.edges(1);
                h = h.min(ph.max(near - gap - y));
            } else {
                h = h.min(bottom - top);
                y = bottom - h;
            }
        } else {
            h = h.min(top + ah - y);
        }
        [
            x.clamp(left, left + aw - w),
            y.clamp(top, top + ah - h),
            w,
            h,
        ]
    }
}

#[test]
fn disclosure_keeps_preview_origin_above_below_and_beside_text() {
    for (point, vertical) in [([500, 750], false), ([500, 70], false), ([500, 790], true)] {
        let placement = Placement {
            point,
            area: [0, 0, 1000, 800],
            source: None,
            preference: "more_room",
            vertical,
            expand_down: true,
        };
        let expanded = [480, 340];
        let preview = placement.geometry([480, 95], expanded).unwrap();
        let pinned = placement.resized(preview, expanded);
        assert_eq!(pinned, [preview[0], preview[1], 480, 340]);
        assert!(pinned[1] + pinned[3] <= 800);
    }
}
