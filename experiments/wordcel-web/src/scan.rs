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
use std::{path::PathBuf, sync::mpsc::Sender};
use wordcel_web::{
    ocr::{Frame, Hit, Recognizer},
    Result,
};

pub struct Selection {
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
    frame: Frame,
    size: [u32; 2],
}

impl Scan {
    fn recognize(engine: &Recognizer, image: DynamicImage) -> Result<Self> {
        let size = [image.width(), image.height()];
        Ok(Self {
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

pub fn replay(path: PathBuf, point: [i32; 2], language: String, commands: Sender<Action>) {
    std::thread::spawn(move || {
        let run = || -> Result<Selection> {
            let engine = Recognizer::new(&language)?;
            let scan = Scan::recognize(&engine, image::open(path)?)?;
            scan.select(point, &language)
                .ok_or_else(|| "Point at a word.".into())
        };
        let _ = commands.send(Action::Scanned(run().map_err(|e| e.to_string())));
    });
}
