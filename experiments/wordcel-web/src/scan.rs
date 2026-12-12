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
    size: [u32; 2],
}

impl Scan {
    fn recognize(engine: &Recognizer, image: DynamicImage, screenshot: bool) -> Result<Self> {
        let size = [image.width(), image.height()];
        Ok(Self {
            snapshot: screenshot.then(|| Arc::new(image.clone())),
            frame: Frame::new(engine.scan(image)?),
            size,
        })
    }

    fn select(&self, point: [i32; 2], language: &str) -> Option<Selection> {
        let point = [
            point[0] as f64 / self.size[0] as f64,
            point[1] as f64 / self.size[1] as f64,
        ];
        let hit = self.frame.hit(point, language)?;
        Some(Selection {
            snapshot: self.snapshot.clone(),
            anchor: None,
            generation: 0,
            text: hit.text.into(),
            query: hit.query.into(),
            language: language.into(),
            start: hit.start,
            end: hit.end,
            vertical: hit.is_vertical,
        })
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
