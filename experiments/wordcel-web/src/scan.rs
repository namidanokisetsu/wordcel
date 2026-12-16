pub mod area;
pub mod live;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;
#[cfg(windows)]
mod windows;
use crate::Action;
use image::DynamicImage;
pub(crate) use platform::{disable_transitions, left_button, place_search, Display};
use std::{
    path::PathBuf,
    sync::{mpsc::Sender, Arc},
};
use wordcel_web::{
    ocr::{self, Frame, Hit},
    Result,
};

#[derive(Clone, Default, PartialEq)]
pub struct Provider {
    pub language: String,
    pub paddle: bool,
}

mod recognizer;
use recognizer::Recognizer;

enum Engine {
    System(ocr::Recognizer),
    Paddle,
}
impl Engine {
    fn new(provider: &Provider) -> Result<Self> {
        if provider.paddle && provider.language == "tr" {
            ocr::paddle::prepare()?;
            return Ok(Self::Paddle);
        }
        Ok(Self::System(ocr::Recognizer::new(&provider.language)?))
    }
    fn scan(&self, image: DynamicImage) -> Result<Vec<ocr::Paragraph>> {
        match self {
            Self::System(engine) => engine.scan(image),
            Self::Paddle => ocr::paddle::scan(image),
        }
    }
}

pub struct Selection {
    pub snapshot: Option<Arc<DynamicImage>>,
    pub anchor: Option<serde_json::Value>,
    pub generation: u64,
    pub text: String,
    pub query: String,
    pub language: String,
    pub start: usize,
    pub end: usize,
    pub vertical: bool,
}

impl Selection {
    pub fn hit(&self) -> Hit<'_> {
        Hit {
            query: &self.query,
            text: &self.text,
            start: self.start,
            end: self.end,
            language: &self.language,
            is_vertical: self.vertical,
            source_box: None,
            pointed_start: None,
        }
    }
}

struct Scan {
    snapshot: Option<Arc<DynamicImage>>,
    frame: Frame,
    crop: Option<[i32; 4]>,
    size: [u32; 2],
}

impl Display {
    fn ocr_scale(self, _size: [u32; 2]) -> [f64; 2] {
        #[cfg(windows)]
        {
            [self.scale; 2]
        }
        #[cfg(target_os = "macos")]
        {
            std::array::from_fn(|i| _size[i] as f64 / self.bounds[i + 2] as f64)
        }
    }
}

// Grow only edges touched by the pointed paragraph, including possible line wraps.
fn expand(
    lines: &[ocr::Paragraph],
    crop: [i32; 4],
    [w, h]: [i32; 2],
    [x, y]: [i32; 2],
) -> [i32; 4] {
    let [l, t, r, b] = crop;
    let (width, height) = (r - l, b - t);
    let (u, v) = (
        (x - l) as f64 / width as f64,
        (y - t) as f64 / height as f64,
    );
    for line in lines {
        let boxes = line.words.iter().filter_map(|word| word.bounds);
        if !boxes.clone().any(|a| {
            (u - a.center_x).abs() <= a.width / 2. && (v - a.center_y).abs() <= a.height / 2.
        }) {
            continue;
        }
        let (mx, my) = (6. / width as f64, 6. / height as f64);
        let mut next = crop;
        // A densely packed page may group many unrelated lines into one paragraph.
        for a in boxes.filter(|a| {
            if line.is_vertical {
                (u - a.center_x).abs() <= a.width / 2.
            } else {
                (v - a.center_y).abs() <= a.height / 2.
            }
        }) {
            let right = a.center_x + a.width / 2. >= 1. - mx;
            let bottom = a.center_y + a.height / 2. >= 1. - my;
            if a.center_x - a.width / 2. <= mx || (bottom && line.is_vertical) {
                next[0] = (l - width / 2).max(0);
            }
            if a.center_y - a.height / 2. <= my {
                next[1] = (t - height / 2).max(0);
            }
            if right {
                next[2] = (r + width / 2).min(w);
            }
            if bottom || (right && !line.is_vertical) {
                next[3] = (b + height / 2).min(h);
            }
        }
        return next;
    }
    crop
}

impl Scan {
    fn recognize(engine: &Recognizer, image: DynamicImage, screenshot: bool) -> Result<Self> {
        let size = [image.width(), image.height()];
        Ok(Self {
            snapshot: screenshot.then(|| Arc::new(image.clone())),
            frame: Frame::new(engine.scan(image)?),
            crop: None,
            size,
        })
    }

    fn pointed(
        engine: &Recognizer,
        image: Arc<DynamicImage>,
        screen: Display,
        point: [i32; 2],
        screenshot: bool,
    ) -> Result<Self> {
        let size = [image.width(), image.height()];
        let [x, y] = screen.pixel(point, size);
        let [sx, sy] = screen.ocr_scale(size);
        let [w, h] = size.map(|n| n as i32);
        let mut crop = [
            (x - (600. * sx) as i32).max(0),
            (y - (240. * sy) as i32).max(0),
            (x + (600. * sx) as i32).min(w),
            (y + (240. * sy) as i32).min(h),
        ];
        let mut retries = 2;
        loop {
            let [l, t, r, b] = crop;
            let lines =
                engine.scan(image.crop_imm(l as u32, t as u32, (r - l) as u32, (b - t) as u32))?;
            if retries > 0 {
                let expanded = expand(&lines, crop, [w, h], [x, y]);
                if expanded != crop {
                    retries -= 1;
                    crop = expanded;
                    continue;
                }
            }
            return Ok(Self {
                snapshot: screenshot.then_some(image),
                frame: Frame::new(lines),
                crop: Some(crop),
                size,
            });
        }
    }

    fn covers(&self, screen: Display, point: [i32; 2]) -> bool {
        let Some([l, t, r, b]) = self.crop else {
            return true;
        };
        let [x, y] = screen.pixel(point, self.size);
        let [sx, sy] = screen.ocr_scale(self.size);
        let [dx, dy] = [(16. * sx) as i32, (16. * sy) as i32];
        (l == 0 || x >= l + dx)
            && (t == 0 || y >= t + dy)
            && (r == self.size[0] as i32 || x < r - dx)
            && (b == self.size[1] as i32 || y < b - dy)
    }

    fn hit<'a>(
        &'a self,
        point: [i32; 2],
        language: &'a str,
    ) -> Option<(Hit<'a>, ocr::BoundingBox)> {
        let [l, t, r, b] = self
            .crop
            .unwrap_or([0, 0, self.size[0] as i32, self.size[1] as i32]);
        let point = [
            (point[0] - l) as f64 / (r - l) as f64,
            (point[1] - t) as f64 / (b - t) as f64,
        ];
        let (hit, mut word) = self.frame.hit_with_bounds(point, language)?;
        // Compare words in image pixels even when a refresh moves the OCR crop.
        word.center_x = l as f64 + word.center_x * (r - l) as f64;
        word.center_y = t as f64 + word.center_y * (b - t) as f64;
        word.width *= (r - l) as f64;
        word.height *= (b - t) as f64;
        Some((hit, word))
    }

    fn select(&self, point: [i32; 2], language: &str) -> Option<Selection> {
        self.hit(point, language)
            .map(|(hit, _)| self.selection(hit))
    }

    fn selection(&self, hit: Hit<'_>) -> Selection {
        Selection {
            snapshot: self.snapshot.clone(),
            anchor: None,
            generation: 0,
            text: hit.text.into(),
            query: hit.query.into(),
            language: hit.language.into(),
            start: hit.start,
            end: hit.end,
            vertical: hit.is_vertical,
        }
    }
}

pub fn replay(
    path: PathBuf,
    point: [i32; 2],
    provider: Provider,
    screenshot: bool,
    commands: Sender<Action>,
) {
    std::thread::spawn(move || {
        let run = || -> Result<Selection> {
            let engine = Recognizer::new(&provider)?;
            let scan = Scan::recognize(&engine, image::open(path)?, screenshot)?;
            scan.select(point, &provider.language)
                .ok_or_else(|| "Point at a word.".into())
        };
        let _ = commands.send(Action::Scanned(run().map_err(|e| e.to_string())));
    });
}

#[cfg(windows)]
#[test]
fn pointed_frame_reuses_the_crop_until_its_inner_edge() {
    let screen = Display {
        bounds: [0, 0, 3840, 2160],
        work: [0, 0, 3840, 2160],
        fullscreen: None,
        scale: 1.5,
    };
    let frame = Scan {
        snapshot: None,
        frame: Frame::new(vec![]),
        crop: Some([0, 0, 1800, 720]),
        size: [3840, 2160],
    };
    assert!(frame.covers(screen, [0, 0]));
    assert!(frame.covers(screen, [1775, 695]));
    assert!(!frame.covers(screen, [1776, 695]));
}
