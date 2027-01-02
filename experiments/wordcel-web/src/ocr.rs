#[cfg(any(windows, target_os = "macos"))]
pub mod paddle;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Recognizer;
#[cfg(target_os = "macos")]
mod vision;
use crate::language::{mark, unspaced};
use serde::{Deserialize, Serialize};
#[cfg(target_os = "macos")]
pub use vision::Recognizer;

#[cfg(any(windows, target_os = "macos"))]
fn contrast_dark_text(image: image::DynamicImage) -> image::DynamicImage {
    use image::GenericImageView;

    let luma = |x, y| {
        let [r, g, b, _] = image.get_pixel(x, y).0.map(u32::from);
        ((299 * r + 587 * g + 114 * b + 500) / 1000) as u8
    };
    let midtone = u8::MAX / 2;
    let dx = (image.width() / 32).max(1) as usize;
    let dy = (image.height() / 32).max(1) as usize;
    if (0..image.height()).step_by(dy).any(|y| {
        (0..image.width()).step_by(dx).any(|x| luma(x, y) > midtone)
    }) {
        return image;
    }
    let mut gray = image::GrayImage::from_fn(image.width(), image.height(), |x, y| {
        image::Luma([luma(x, y)])
    });
    let range = gray
        .as_raw()
        .iter()
        .try_fold((u8::MAX, 0), |(low, high), &v| {
            (v <= midtone).then_some((low.min(v), high.max(v)))
        });
    let Some((low, high)) = range.filter(|(low, high)| high - low >= u8::MAX / 16) else {
        return image;
    };
    let range = u16::from(high - low);
    for pixel in gray.as_mut() {
        *pixel = (255 - (u16::from(*pixel - low) * 255 + range / 2) / range) as u8;
    }
    gray.into()
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct BoundingBox {
    pub center_x: f64,
    pub center_y: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corners: Option<[[f64; 2]; 4]>,
}

impl BoundingBox {
    pub(crate) fn from_corners(corners: [[f64; 2]; 4]) -> Self {
        let [left, right] = corners.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], [x, _]| {
            [lo.min(*x), hi.max(*x)]
        });
        let [top, bottom] = corners.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], [_, y]| {
            [lo.min(*y), hi.max(*y)]
        });
        Self {
            center_x: (left + right) / 2.,
            center_y: (top + bottom) / 2.,
            width: right - left,
            height: bottom - top,
            corners: Some(corners),
        }
    }

    pub fn contains(self, point: [f64; 2]) -> bool {
        if (point[0] - self.center_x).abs() > self.width / 2.
            || (point[1] - self.center_y).abs() > self.height / 2.
        {
            return false;
        }
        let Some(corners) = self.corners else {
            return true;
        };
        let mut positive = false;
        let mut negative = false;
        for (a, b) in corners.into_iter().zip(corners.into_iter().cycle().skip(1)) {
            let cross = (b[0] - a[0]) * (point[1] - a[1]) - (b[1] - a[1]) * (point[0] - a[0]);
            positive |= cross > 0.;
            negative |= cross < 0.;
        }
        !(positive && negative)
    }

    fn axes(self, vertical: bool) -> (f64, f64, f64, f64) {
        if vertical {
            (self.center_y, self.height, self.center_x, self.width)
        } else {
            (self.center_x, self.width, self.center_y, self.height)
        }
    }

    fn shares_gap(self, other: Self, point: [f64; 2], vertical: bool) -> bool {
        let (a, w, c, h) = self.axes(vertical);
        let (b, v, d, k) = other.axes(vertical);
        let (along, across) = if vertical {
            (point[1], point[0])
        } else {
            (point[0], point[1])
        };
        let direction = if b > a { 1.0 } else { -1.0 };
        let near = a + direction * w / 2.0;
        let gap = direction * (b - direction * v / 2.0 - near);
        let distance = direction * (along - near);
        gap > 0.0
            && gap <= w.min(v) / 2.0
            && (0.0..=gap / 2.0).contains(&distance)
            && across >= (c - h / 2.0).max(d - k / 2.0)
            && across <= (c + h / 2.0).min(d + k / 2.0)
    }
}

#[derive(Deserialize, Serialize)]
pub struct Word {
    pub text: String,
    #[serde(rename = "box")]
    pub bounds: Option<BoundingBox>,
    pub source_start: Option<isize>,
}

#[derive(Deserialize, Serialize)]
pub struct Paragraph {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_lines: Vec<String>,
    pub full_text: String,
    pub words: Vec<Word>,
    #[serde(rename = "box")]
    pub bounds: Option<BoundingBox>,
    pub is_vertical: bool,
}

#[derive(Serialize)]
pub struct Hit<'a> {
    pub query: &'a str,
    pub text: &'a str,
    pub start: usize,
    pub end: usize,
    pub language: &'a str,
    pub is_vertical: bool,
    pub source_box: Option<BoundingBox>,
    pub pointed_start: Option<usize>,
}

struct PositionedWord {
    start: usize,
    clusters: Vec<usize>,
    trimmed: (usize, usize),
}

struct PreparedParagraph {
    paragraph: Paragraph,
    bytes: Vec<usize>,
    words: Vec<Option<PositionedWord>>,
}

pub struct Frame(Vec<PreparedParagraph>);

impl Frame {
    pub fn new(paragraphs: Vec<Paragraph>) -> Self {
        Self(
            paragraphs
                .into_iter()
                .map(|paragraph| {
                    let text = &paragraph.full_text;
                    let bytes: Vec<_> = text
                        .char_indices()
                        .map(|(i, _)| i)
                        .chain([text.len()])
                        .collect();
                    let mut cursor = 0;
                    let words = paragraph
                        .words
                        .iter()
                        .map(|word| {
                            let start = match word.source_start {
                                Some(n) => usize::try_from(n).ok()?,
                                None => bytes
                                    .binary_search(
                                        &(bytes[cursor]
                                            + text[bytes[cursor]..].find(&word.text)?),
                                    )
                                    .ok()?,
                            };
                            if start < cursor
                                || !text.get(*bytes.get(start)?..)?.starts_with(&word.text)
                            {
                                return None;
                            }
                            let length = word.text.chars().count();
                            cursor = start + length;
                            let clusters = word
                                .text
                                .chars()
                                .enumerate()
                                .filter(|(i, c)| *i == 0 || !mark(*c))
                                .map(|(i, _)| i)
                                .chain([length])
                                .collect();
                            let punctuation = |c| ".,!?;:()[]{}\"“”".contains(c);
                            let visible = word.text.trim_matches(punctuation);
                            let left = word.text[..word.text.find(visible)?].chars().count();
                            Some(PositionedWord {
                                start,
                                clusters,
                                trimmed: (start + left, start + left + visible.chars().count()),
                            })
                        })
                        .collect();
                    PreparedParagraph {
                        paragraph,
                        bytes,
                        words,
                    }
                })
                .collect(),
        )
    }

    pub fn hit<'a>(&'a self, point: [f64; 2], language: &'a str) -> Option<Hit<'a>> {
        self.hit_with_bounds(point, language).map(|(hit, _)| hit)
    }

    pub fn hit_with_bounds<'a>(
        &'a self,
        point: [f64; 2],
        language: &'a str,
    ) -> Option<(Hit<'a>, BoundingBox)> {
        let interpolate = unspaced(language);
        let mut angled = None;
        let mut best_angled = f64::INFINITY;
        for prepared in &self.0 {
            let p = &prepared.paragraph;
            let mut nearest = None;
            let mut best = f64::INFINITY;
            for (i, (word, position)) in p.words.iter().zip(&prepared.words).enumerate() {
                let (Some(b), Some(pos)) = (word.bounds, position) else {
                    continue;
                };
                if word.text.is_empty() {
                    continue;
                }
                let left = b.center_x - b.width / 2.0;
                let top = b.center_y - b.height / 2.0;
                let inside = b.contains(point);
                if !inside
                    && !(interpolate
                        && [i.checked_sub(1), Some(i + 1)]
                            .into_iter()
                            .flatten()
                            .filter_map(|j| p.words.get(j)?.bounds)
                            .any(|n| b.shares_gap(n, point, p.is_vertical)))
                {
                    continue;
                }
                let (start, end) = if interpolate {
                    let fraction = if p.is_vertical && b.height != 0.0 {
                        (point[1] - top) / b.height
                    } else if b.width != 0.0 {
                        (point[0] - left) / b.width
                    } else {
                        0.0
                    };
                    let count = pos.clusters.len() - 1;
                    let at = ((fraction * count as f64) as usize).min(count - 1);
                    (
                        pos.start + pos.clusters[at],
                        pos.start + pos.clusters[at + 1],
                    )
                } else {
                    pos.trimmed
                };
                if start == end {
                    continue;
                }
                let bytes = &prepared.bytes;
                let query = &p.full_text[bytes[start]..if interpolate {
                    p.full_text.len()
                } else {
                    bytes[end]
                }];
                let hit = Hit {
                    query,
                    text: &p.full_text,
                    start,
                    end,
                    language,
                    is_vertical: p.is_vertical,
                    source_box: p.bounds,
                    pointed_start: None,
                };
                if !interpolate && b.corners.is_none() {
                    return Some((hit, b));
                }
                let scale = |v| if v == 0.0 { 1.0 } else { v };
                let distance = ((point[0] - b.center_x) / scale(b.width)).powi(2)
                    + ((point[1] - b.center_y) / scale(b.height)).powi(2);
                if !interpolate {
                    if distance < best_angled {
                        best_angled = distance;
                        angled = Some((hit, b));
                    }
                } else if distance < best {
                    best = distance;
                    nearest = Some((hit, b));
                }
            }
            if nearest.is_some() {
                return nearest;
            }
        }
        angled
    }
}

#[test]
fn tilted_words_do_not_pick_an_earlier_line_inside_its_outer_box() {
    let lines = [("first", 0.), ("second", 0.12), ("third", 0.24)];
    let frame = Frame::new(
        lines.into_iter().map(|(text, shift)| {
            let corners = [[0.1, 0.4], [0.7, 0.1], [0.7, 0.22], [0.1, 0.52]]
                .map(|[x, y]| [x, y + shift]);
            let bounds = Some(BoundingBox::from_corners(corners));
            Paragraph {
                source_lines: Vec::new(),
                full_text: text.into(),
                words: vec![Word { text: text.into(), bounds, source_start: Some(0) }],
                bounds,
                is_vertical: false,
            }
        }).collect(),
    );
    for (y, expected) in [(0.28, "first"), (0.40, "second"), (0.50, "third")] {
        assert_eq!(frame.hit([0.45, y], "tr").unwrap().query, expected);
    }
}
