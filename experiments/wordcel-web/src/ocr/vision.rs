use super::{BoundingBox, Paragraph, Word};
use crate::Result;
use image::{DynamicImage, ImageFormat};
use objc2::{
    msg_send,
    rc::{autoreleasepool, Retained},
    AnyThread,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSRange, NSString};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRecognizedTextObservation,
    VNRectangleObservation, VNRequest, VNRequestTextRecognitionLevel,
};
use std::io::Cursor;

pub struct Recognizer {
    request: Retained<VNRecognizeTextRequest>,
    per_character: bool,
}

fn select(code: &str, supported: Vec<String>) -> Result<String> {
    let input = code.replace('_', "-").to_ascii_lowercase();
    let requested = match input.as_str() {
        "cmn" => "zh",
        "zh-tw" | "zh-hk" => "zh-hant",
        "zh-cn" | "zh-sg" => "zh-hans",
        other => other,
    };
    if let Some(tag) = supported
        .iter()
        .find(|tag| tag.eq_ignore_ascii_case(requested))
    {
        return Ok(tag.clone());
    }
    let mut parts = requested.split('-');
    let base = parts.next().unwrap();
    let script = parts.find(|s| s.len() == 4);
    for tag in supported {
        let key = tag.to_ascii_lowercase();
        if key.split('-').next() == Some(base)
            && script.is_none_or(|s| key.split('-').any(|p| p == s))
        {
            return Ok(tag);
        }
    }
    Err(format!("This Mac does not support {code} screen recognition.").into())
}

fn bounds(rect: CGRect) -> BoundingBox {
    let left = rect.origin.x.max(0.);
    let right = (rect.origin.x + rect.size.width).min(1.);
    let top = (1. - (rect.origin.y + rect.size.height)).max(0.);
    let bottom = (1. - rect.origin.y).min(1.);
    BoundingBox {
        corners: None,
        center_x: (left + right) / 2.,
        center_y: (top + bottom) / 2.,
        width: (right - left).max(0.),
        height: (bottom - top).max(0.),
    }
}

fn word_bounds(observation: &VNRectangleObservation) -> BoundingBox {
    let corners = unsafe {
        [observation.topLeft(), observation.topRight(), observation.bottomRight(), observation.bottomLeft()]
    }.map(|point| [point.x, 1. - point.y]);
    // Keep the fast rectangle path for horizontal text and the existing
    // character interpolation for vertical text.
    if (corners[0][1] - corners[1][1]).abs() > 0.0001
        && (corners[0][0] - corners[1][0]).abs() > 0.0001
    {
        BoundingBox::from_corners(corners)
    } else {
        bounds(unsafe { observation.boundingBox() })
    }
}

fn paragraph(
    line: &VNRecognizedTextObservation,
    per_character: bool,
    size: (u32, u32),
) -> Option<Paragraph> {
    let candidate = line.topCandidates(1).firstObject()?;
    let original = candidate.string().to_string();
    let text = original.trim();
    let area = bounds(unsafe { line.boundingBox() });
    if text.is_empty() || area.width <= 0. || area.height <= 0. {
        return None;
    }
    let mut words: Vec<Word> = vec![];
    let mut chars = text.chars().peekable();
    let mut offset = original[..original.len() - original.trim_start().len()]
        .encode_utf16()
        .count();
    let mut adjacent = false;
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            offset += c.len_utf16();
            adjacent = false;
            continue;
        }
        let mut token = c.to_string();
        if !per_character {
            while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
                token.push(c)
            }
        }
        let length = token.encode_utf16().count();
        // Vision takes NSString offsets. This selector is absent from the generated bindings.
        let range = NSRange::new(offset, length);
        let mut error: *mut NSError = std::ptr::null_mut();
        let rectangle: Option<Retained<VNRectangleObservation>> = unsafe {
            msg_send![&*candidate, boundingBoxForRange: range, error: &mut error as *mut *mut NSError]
        };
        let Some(rectangle) = rectangle.filter(|_| error.is_null()) else {
            words = vec![Word {
                text: text.into(),
                bounds: Some(area),
                source_start: None,
            }];
            break;
        };
        let b = Some(word_bounds(&rectangle));
        if let Some(previous) = words
            .last_mut()
            .filter(|w| per_character && adjacent && w.bounds == b)
        {
            previous.text.push_str(&token);
        } else {
            words.push(Word {
                text: token,
                bounds: b,
                source_start: None,
            });
        }
        adjacent = true;
        offset += length;
    }
    Some(Paragraph {
        source_lines: vec![],
        full_text: text.into(),
        words,
        bounds: Some(area),
        is_vertical: area.height * size.1 as f64 > area.width * size.0 as f64 * 1.5,
    })
}

impl Recognizer {
    pub fn new(code: &str) -> Result<Self> {
        autoreleasepool(|_| {
            let request = VNRecognizeTextRequest::new();
            request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
            let supported = unsafe { request.supportedRecognitionLanguagesAndReturnError() }
                .map_err(|e| e.to_string())?;
            let tag = select(code, supported.iter().map(|s| s.to_string()).collect())?;
            let per_character = matches!(
                tag.to_ascii_lowercase().split('-').next(),
                Some("ja" | "zh")
            );
            request.setRecognitionLanguages(&NSArray::from_retained_slice(&[NSString::from_str(
                &tag,
            )]));
            request.setUsesLanguageCorrection(true);
            Ok(Self {
                request,
                per_character,
            })
        })
    }

    pub fn scan(&self, image: DynamicImage) -> Result<Vec<Paragraph>> {
        let size = (image.width(), image.height());
        let mut encoded = Cursor::new(Vec::new());
        image.into_rgb8().write_to(&mut encoded, ImageFormat::Png)?;
        autoreleasepool(|_| {
            let data = NSData::with_bytes(encoded.get_ref());
            let handler = VNImageRequestHandler::initWithData_options(
                VNImageRequestHandler::alloc(),
                &data,
                &NSDictionary::new(),
            );
            let requests = NSArray::<VNRequest>::from_slice(&[&self.request]);
            handler
                .performRequests_error(&requests)
                .map_err(|e| e.to_string())?;
            let Some(results) = self.request.results() else {
                return Ok(vec![]);
            };
            Ok(results
                .iter()
                .filter_map(|line| paragraph(&line, self.per_character, size))
                .collect())
        })
    }
}
