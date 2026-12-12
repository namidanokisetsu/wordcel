use crate::ocr::Paragraph;
use serde::{Deserialize, Serialize};

pub fn passage(paragraphs: &[Paragraph]) -> String {
    let mut blocks: Vec<_> = paragraphs
        .iter()
        .filter(|p| !p.full_text.trim().is_empty())
        .collect();
    let vertical = blocks.iter().all(|p| p.is_vertical);
    let order = |p: &Paragraph| match p.bounds {
        Some(b) if vertical => (-b.center_x, b.center_y),
        Some(b) => (b.center_y - b.height / 2., b.center_x),
        None => (f64::INFINITY, 0.),
    };
    blocks.sort_by(|a, b| {
        order(a)
            .partial_cmp(&order(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    blocks
        .into_iter()
        .flat_map(|p| {
            if p.source_lines.is_empty() {
                std::slice::from_ref(&p.full_text)
            } else {
                p.source_lines.as_slice()
            }
        })
        .map(|s| s.trim_matches(['\r', '\n']))
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Drag {
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub size: [u32; 2],
}

impl Drag {
    pub fn crop(self, pixels: [u32; 2]) -> Option<[u32; 4]> {
        let mut rect = [0; 4];
        for i in 0..2 {
            let (a, b) = (self.start[i], self.end[i]);
            if !a.is_finite() || !b.is_finite() || self.size[i] == 0 {
                return None;
            }
            let extent = self.size[i] as f64;
            let left = a.min(b).floor().clamp(0., extent);
            let right = a.max(b).ceil().clamp(0., extent);
            if right - left < 2. {
                return None;
            }
            // Round each physical edge, including the fractional origin.
            let scale = pixels[i] as f64 / extent;
            let physical = |v: f64| (v * scale).round_ties_even() as u32;
            rect[i] = physical(left);
            rect[i + 2] = physical(right).checked_sub(rect[i]).filter(|n| *n > 0)?;
        }
        Some(rect)
    }
}
