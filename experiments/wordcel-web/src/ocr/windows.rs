use super::{BoundingBox, Paragraph, Word};
use crate::Result;
use image::DynamicImage;
use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};

fn normalized(code: &str) -> String {
    match code.to_ascii_lowercase().replace('_', "-").as_str() {
        "cmn" => "zh",
        "fil" => "tl",
        "zh-tw" | "zh-hk" => "zh-hant",
        other => other,
    }
    .into()
}

fn select(code: &str, languages: &[String]) -> Result<String> {
    let requested = normalized(code);
    let mut parts = requested.split('-');
    let base = parts.next().unwrap();
    let script = parts.find(|s| s.len() == 4);
    let available: indexmap::IndexMap<_, _> =
        languages.iter().map(|s| (normalized(s), s)).collect();
    if let Some(tag) = available.get(&requested) {
        return Ok((*tag).clone());
    }
    for (key, value) in available {
        if key.split('-').next() == Some(base)
            && script.is_none_or(|s| key.split('-').any(|p| p == s))
        {
            return Ok(value.clone());
        }
    }
    Err(
        format!("Install the {code} OCR language pack in Windows Settings > Time & language.")
            .into(),
    )
}

fn japanese(c: char) -> bool {
    matches!(c as u32,0x3001..=0x30ff|0x3400..=0x9fff|0xf900..=0xfaff|0xff66..=0xff9f|0x20000..=0x323af)
}

fn paragraph(
    text: &str,
    items: Vec<(String, BoundingBox)>,
    size: (u32, u32),
    ja: bool,
    tr: bool,
) -> Option<Paragraph> {
    let text = text.trim();
    let first = items.first()?.1;
    let last = items.last()?.1;
    if text.is_empty() {
        return None;
    }
    let vertical = (last.center_y - first.center_y).abs() * size.1 as f64
        > (last.center_x - first.center_x).abs() * size.0 as f64;
    let mut left = f64::INFINITY;
    let mut top = f64::INFINITY;
    let mut right = f64::NEG_INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    for (_, b) in &items {
        left = left.min(b.center_x - b.width / 2.);
        right = right.max(b.center_x + b.width / 2.);
        top = top.min(b.center_y - b.height / 2.);
        bottom = bottom.max(b.center_y + b.height / 2.);
    }
    let bounds = Some(BoundingBox {
        corners: None,
        center_x: left + (right - left) / 2.,
        center_y: top + (bottom - top) / 2.,
        width: right - left,
        height: bottom - top,
    });
    let mut words = vec![];
    let mut full = String::new();
    let mut remaining = text;
    let mut offset = 0;
    for (word, b) in items {
        let Some((separator, rest)) = remaining.split_once(&word) else {
            return Some(Paragraph {
                source_lines: vec![],
                full_text: text.into(),
                words: vec![Word {
                    text: text.into(),
                    bounds,
                    source_start: Some(0),
                }],
                bounds,
                is_vertical: vertical,
            });
        };
        if !(ja
            && separator == " "
            && full.chars().next_back().is_some_and(japanese)
            && word.chars().next().is_some_and(japanese))
        {
            full.push_str(separator);
            offset += separator.chars().count();
        }
        let start = offset;
        full.push_str(&word);
        offset += word.chars().count();
        let spans = if tr && !vertical && word.contains(['?', '!', '"', '“', '”']) {
            crate::language::word_spans(&word, "tr")
        } else {
            vec![]
        };
        if spans.len() > 1 {
            // Windows can return several words and punctuation in one box.
            let width = b.width / (offset - start) as f64;
            let left = b.center_x - b.width / 2.;
            for (first, last) in spans {
                words.push(Word {
                    text: word.chars().skip(first).take(last - first).collect(),
                    bounds: Some(BoundingBox {
                        corners: None,
                        center_x: left + (first + last) as f64 * width / 2.,
                        width: (last - first) as f64 * width,
                        ..b
                    }),
                    source_start: Some((start + first) as isize),
                });
            }
        } else {
            words.push(Word {
                text: word,
                bounds: Some(b),
                source_start: Some(start as isize),
            });
        }
        remaining = rest;
    }
    full.push_str(remaining);
    Some(Paragraph {
        source_lines: vec![],
        full_text: full,
        words,
        bounds,
        is_vertical: vertical,
    })
}

// The recognition thread owns the apartment and releases all WinRT objects first.
struct Apartment(std::marker::PhantomData<*mut ()>);
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

pub struct Recognizer {
    engine: OcrEngine,
    japanese: bool,
    turkish: bool,
    max: u32,
    _apartment: Apartment,
}

impl Recognizer {
    pub fn new(code: &str) -> Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        let apartment = Apartment(std::marker::PhantomData);
        let mut languages = vec![];
        for language in OcrEngine::AvailableRecognizerLanguages()? {
            languages.push(language.LanguageTag()?.to_string());
        }
        let tag = select(code, &languages)?;
        let language = Language::CreateLanguage(&tag.into())?;
        let base = code.split('-').next();
        Ok(Self {
            engine: OcrEngine::TryCreateFromLanguage(&language)?,
            japanese: base == Some("ja"),
            turkish: base == Some("tr"),
            max: OcrEngine::MaxImageDimension()?,
            _apartment: apartment,
        })
    }

    pub fn scan(&self, mut image: DynamicImage) -> Result<Vec<Paragraph>> {
        let dim = image.width().max(image.height());
        if image.width().min(image.height()) == 0 {
            return Err("Screen recognition needs a nonempty image.".into());
        }
        if self.turkish {
            image = super::contrast_dark_text(image);
        }
        if dim > self.max {
            let ratio = self.max as f64 / dim as f64;
            let fit = |n: u32| (n as f64 * ratio).round_ties_even().max(1.) as u32;
            image = image.resize_exact(
                fit(image.width()),
                fit(image.height()),
                image::imageops::FilterType::CatmullRom,
            );
        }
        let size = (image.width(), image.height());
        let mut rgba = image.into_rgba8();
        for pixel in rgba.pixels_mut() {
            pixel.0.swap(0, 2)
        }
        let writer = DataWriter::new()?;
        writer.WriteBytes(&rgba)?;
        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            size.0 as i32,
            size.1 as i32,
            BitmapAlphaMode::Ignore,
        )?;
        let result = self.engine.RecognizeAsync(&bitmap).and_then(|op| op.join());
        bitmap.Close()?;
        let mut paragraphs = vec![];
        for line in result?.Lines()? {
            let mut items = vec![];
            for word in line.Words()? {
                let r = word.BoundingRect()?;
                let (w, h) = (size.0 as f64, size.1 as f64);
                let (x, y) = (r.X as f64, r.Y as f64);
                let (left, top) = ((x / w).max(0.), (y / h).max(0.));
                let (right, bottom) = (
                    ((x + r.Width as f64) / w).min(1.),
                    ((y + r.Height as f64) / h).min(1.),
                );
                items.push((
                    word.Text()?.to_string(),
                    BoundingBox {
                        corners: None,
                        center_x: (left + right) / 2.,
                        center_y: (top + bottom) / 2.,
                        width: (right - left).max(0.),
                        height: (bottom - top).max(0.),
                    },
                ));
            }
            if let Some(p) = paragraph(
                &line.Text()?.to_string(),
                items,
                size,
                self.japanese,
                self.turkish,
            ) {
                paragraphs.push(p)
            }
        }
        Ok(paragraphs)
    }
}

#[test]
fn turkish_lookup_stops_at_punctuation_inside_windows_word_boxes() {
    let bounds = BoundingBox {
        corners: None,
        center_x: 0.6,
        center_y: 0.2,
        width: 0.4,
        height: 0.1,
    };
    let context = "Kaç adımı'?ll";
    let result = paragraph(
        context,
        vec![
            (
                "Kaç".into(),
                BoundingBox {
                    corners: None,
                    center_x: 0.2,
                    ..bounds
                },
            ),
            ("adımı'?ll".into(), bounds),
        ],
        (800, 400),
        false,
        true,
    )
    .unwrap();
    let frame = super::Frame::new(vec![result]);
    let hit = frame.hit([0.5, 0.2], "tr").unwrap();
    assert_eq!((hit.query, hit.text, hit.start, hit.end), ("adımı", context, 4, 9));
}
