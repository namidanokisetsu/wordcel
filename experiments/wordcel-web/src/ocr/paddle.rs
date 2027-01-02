use super::{BoundingBox, Paragraph, Word};
use crate::{language::word_spans, Result};
use image::{imageops::FilterType, DynamicImage};
use ort::{session::Session, value::Tensor};
use std::{path::PathBuf, sync::Mutex};

struct Paddle {
    det: Session,
    rec: Session,
    alphabet: Vec<String>,
}

static ENGINE: Mutex<Option<Paddle>> = Mutex::new(None);

fn directory() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    if let Some(contents) = std::env::current_exe()?
        .parent()
        .and_then(|path| path.parent())
    {
        let models = contents.join("Resources/paddle");
        if models.join("rec.onnx").is_file() {
            return Ok(models);
        }
    }
    #[cfg(windows)]
    if let Some(dir) = std::env::current_exe()?
        .parent()
        .map(|base| base.join("resources/paddle"))
    {
        if dir.join(RUNTIME).is_file() {
            return Ok(dir);
        }
    }
    Ok(
        directories::ProjectDirs::from("org", "Wordcel", "Wordcel Rust Dev")
            .ok_or("Missing application data directory")?
            .data_local_dir()
            .join("languages/tr/paddle/3.7.0"),
    )
}

#[cfg(windows)]
const RUNTIME: &str = "onnxruntime.dll";
#[cfg(target_os = "macos")]
const RUNTIME: &str = "libonnxruntime.dylib";

fn runtime(dir: &std::path::Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(library) = std::env::current_exe()
        .ok()
        .and_then(|path| {
            let contents = path.parent()?.parent()?;
            Some(contents.join("Frameworks").join(RUNTIME))
        })
        .filter(|path| path.is_file())
    {
        return library;
    }
    dir.join(RUNTIME)
}

pub fn installed() -> bool {
    directory().is_ok_and(|dir| {
        runtime(&dir).is_file()
            && ["alphabet.json", "det.onnx", "rec.onnx"]
                .iter()
                .all(|name| dir.join(name).is_file())
    })
}

pub fn runtime_available() -> bool {
    directory().is_ok_and(|dir| runtime(&dir).is_file())
}

pub(crate) fn runtime_for_resources(resources: &std::path::Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(library) = resources
        .parent()
        .map(|contents| contents.join("Frameworks").join(RUNTIME))
        .filter(|path| path.is_file())
    {
        return library;
    }
    let bundled = resources.join("paddle").join(RUNTIME);
    if bundled.is_file() {
        return bundled;
    }
    directory()
        .map(|directory| runtime(&directory))
        .unwrap_or(bundled)
}

pub fn init_runtime() -> Result<()> {
    init_runtime_from(&runtime(&directory()?))
}

pub(crate) fn init_runtime_from(library: &std::path::Path) -> Result<()> {
    static INITIALIZED: Mutex<bool> = Mutex::new(false);
    let mut initialized = INITIALIZED
        .lock()
        .map_err(|_| "ONNX runtime unavailable.")?;
    if *initialized {
        return Ok(());
    }
    #[cfg(windows)]
    {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(std::fs::read(library)?);
        if format!("{digest:x}")
            != "443c0065fcdba17618ddef05050308f4b471893c5c7da0337d6957c9073ad8a7"
        {
            return Err("Unexpected ONNX runtime.".into());
        }
    }
    ort::init_from(library)?.commit();
    *initialized = true;
    Ok(())
}

pub fn prepare() -> Result<()> {
    let mut slot = ENGINE.lock().map_err(|_| "OCR unavailable.")?;
    if slot.is_some() {
        return Ok(());
    }
    let dir = directory()?;
    if !installed() {
        return Err("Install the Turkish PaddleOCR model first.".into());
    }
    let alphabet: Vec<String> = serde_json::from_slice(&std::fs::read(dir.join("alphabet.json"))?)?;
    if alphabet.len() != 18710 {
        return Err("Unexpected recognition alphabet.".into());
    }
    init_runtime()?;
    let load = |name: &str| -> Result<Session> {
        Ok(Session::builder()?
            .with_intra_threads(4)?
            .with_inter_threads(1)?
            .with_intra_op_spinning(false)?
            .commit_from_file(dir.join(name))?)
    };
    *slot = Some(Paddle {
        det: load("det.onnx")?,
        rec: load("rec.onnx")?,
        alphabet,
    });
    Ok(())
}

pub fn scan(image: DynamicImage) -> Result<Vec<Paragraph>> {
    scan_until(image, None)
}

use std::sync::atomic::{AtomicBool, Ordering};
pub fn scan_until(image: DynamicImage, stopped: Option<&AtomicBool>) -> Result<Vec<Paragraph>> {
    let mut slot = ENGINE.lock().map_err(|_| "OCR unavailable.")?;
    slot.as_mut()
        .ok_or("PaddleOCR is not ready.")?
        .scan(image, stopped)
}

fn pixels(image: &DynamicImage, w: u32, h: u32, stride: u32, det: bool) -> Result<Tensor<f32>> {
    let rgb = image.resize_exact(w, h, FilterType::Triangle).into_rgb8();
    let mut data = vec![0f32; (stride * h * 3) as usize];
    for (x, y, p) in rgb.enumerate_pixels() {
        for c in 0..3 {
            let v = p[2 - c] as f32 / 255.;
            data[(c * h as usize + y as usize) * stride as usize + x as usize] = if det {
                (v - [0.485, 0.456, 0.406][c]) / [0.229, 0.224, 0.225][c]
            } else {
                v * 2. - 1.
            };
        }
    }
    Ok(Tensor::from_array((
        [1usize, 3, h as usize, stride as usize],
        data,
    ))?)
}

struct Region {
    bounds: [u32; 4],
    slope: f64,
    line_height: u32,
}

impl Region {
    fn crop(&self, image: &DynamicImage) -> DynamicImage {
        let [l, t, r, b] = self.bounds;
        if self.slope == 0. {
            return image.crop_imm(l, t, r - l, b - t);
        }
        // Keep x unchanged so CTC positions still address the original screen columns.
        let center = (b as f64 + t as f64 - self.line_height as f64) / 2.;
        image::RgbaImage::from_fn(r - l, self.line_height, |x, y| {
            let source_y = center + y as f64 + self.slope * (x as f64 - (r - l) as f64 / 2.);
            image::imageops::interpolate_bilinear(
                image,
                (x + l) as f32,
                source_y.clamp(0., image.height() as f64 - 1.) as f32,
            )
            .unwrap()
        })
        .into()
    }
}

// Fit the detector's column midpoints. Straight lines retain the original crop.
fn baseline(columns: &[(usize, usize)]) -> (f64, f64) {
    let mut sx = 0.;
    let mut sy = 0.;
    let mut xx = 0.;
    let mut xy = 0.;
    for (x, &(top, bottom)) in columns.iter().enumerate() {
        let x = x as f64;
        let y = (top + bottom) as f64 / 2.;
        sx += x;
        sy += y;
        xx += x * x;
        xy += x * y;
    }
    let n = columns.len() as f64;
    let slope = (xy - sx * sy / n) / (xx - sx * sx / n);
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for (x, &(top, bottom)) in columns.iter().enumerate() {
        low = low.min(top as f64 - slope * x as f64);
        high = high.max(bottom as f64 - slope * x as f64);
    }
    (slope, high - low)
}

fn regions(scores: &[f32], width: usize, height: usize, w: u32, h: u32) -> Vec<Region> {
    let mut ink: Vec<bool> = scores.iter().map(|&v| v > 0.3).collect();
    let mut boxes = Vec::new();
    let mut stack = Vec::new();
    let mut columns = vec![(height, 0); width];
    for index in 0..ink.len() {
        if !std::mem::take(&mut ink[index]) {
            continue;
        }
        stack.push(index);
        let (mut l, mut t, mut r, mut b) = (width, height, 0, 0);
        let mut sum = 0.;
        let mut count = 0;
        while let Some(i) = stack.pop() {
            let (x, y) = (i % width, i / width);
            columns[x].0 = columns[x].0.min(y);
            columns[x].1 = columns[x].1.max(y + 1);
            l = l.min(x);
            t = t.min(y);
            r = r.max(x + 1);
            b = b.max(y + 1);
            sum += scores[i];
            count += 1;
            for row in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for col in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let k = row * width + col;
                    if std::mem::take(&mut ink[k]) {
                        stack.push(k);
                    }
                }
            }
        }
        let (a, d) = ((r - l) as f64, (b - t) as f64);
        let valid = a.min(d) >= 3. && sum >= 0.6 * count as f32;
        let (slope, thickness) = if valid && a > d {
            baseline(&columns[l..r])
        } else {
            (0., d)
        };
        columns[l..r].fill((height, 0));
        if !valid {
            continue;
        }
        let (slope, thickness) = if thickness < d {
            (slope, thickness)
        } else {
            (0., d)
        };
        let margin = 1.5 * a * thickness / (2. * (a + thickness));
        let scale = |v: f64, dim: usize, limit: u32| {
            (v * limit as f64 / dim as f64)
                .round()
                .clamp(0., limit as f64) as u32
        };
        let rect = [
            scale(l as f64 - margin, width, w),
            scale(t as f64 - margin, height, h),
            scale(r as f64 + margin, width, w),
            scale(b as f64 + margin, height, h),
        ];
        if rect[2] > rect[0] + 3 && rect[3] > rect[1] + 3 {
            boxes.push(Region {
                bounds: rect,
                slope: slope * (h as f64 / height as f64) / (w as f64 / width as f64),
                line_height: scale(thickness + 2. * margin, height, h).max(1),
            });
        }
    }
    boxes.sort_by_key(|r| (r.bounds[1], r.bounds[0]));
    boxes
}

impl Paddle {
    fn scan(
        &mut self,
        image: DynamicImage,
        stopped: Option<&AtomicBool>,
    ) -> Result<Vec<Paragraph>> {
        let cancelled = || stopped.is_some_and(|s| s.load(Ordering::Relaxed));
        if cancelled() {
            return Err("Scan ended.".into());
        }
        let (w, h) = (image.width(), image.height());
        if w == 0 || h == 0 {
            return Ok(vec![]);
        }
        let image = super::contrast_dark_text(image);
        let ratio = (64. / w.min(h) as f64).max(1.).min(4000. / w.max(h) as f64);
        let dim = |n: u32| ((n as f64 * ratio / 32.).round() as u32).max(1) * 32;
        let input = pixels(&image, dim(w), dim(h), dim(w), true)?;
        let result = self.det.run(ort::inputs![input])?;
        let (shape, scores) = result[0].try_extract_tensor::<f32>()?;
        let [1, 1, rows, cols] = **shape else {
            return Err("Invalid detection output.".into());
        };
        let boxes = regions(scores, cols as usize, rows as usize, w, h);
        let mut lines = vec![];
        for region in boxes {
            if cancelled() {
                return Err("Scan ended.".into());
            }
            let crop = region.crop(&image);
            let scaled = (48. * crop.width() as f64 / crop.height() as f64)
                .ceil()
                .clamp(1., 3200.) as u32;
            let stride = 320.max(scaled);
            let tensor = pixels(&crop, scaled, 48, stride, false)?;
            let result = self.rec.run(ort::inputs![tensor])?;
            let (shape, scores) = result[0].try_extract_tensor::<f32>()?;
            let [1, steps, classes] = **shape else {
                return Err("Invalid recognition output.".into());
            };
            if classes as usize != self.alphabet.len() {
                return Err("Invalid alphabet.".into());
            }
            let indices = scores.chunks_exact(classes as usize).map(|row| {
                row.iter()
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .unwrap()
                    .0
            });
            let length = steps as f64 * scaled as f64 / stride as f64;
            if let Some(line) = decode(indices, &self.alphabet, length, &region, [w, h]) {
                lines.push(line);
            }
        }
        Ok(group(lines, w as f64 / h as f64))
    }
}

fn decode(
    indices: impl Iterator<Item = usize>,
    alphabet: &[String],
    length: f64,
    region: &Region,
    [w, h]: [u32; 2],
) -> Option<Paragraph> {
    let [l, t, r, b] = region.bounds;
    let mut full_text = String::new();
    let mut previous = 0;
    let mut positions = vec![];
    for (i, key) in indices.enumerate() {
        if key != 0 && key != previous {
            full_text.push_str(&alphabet[key]);
            positions.extend(alphabet[key].chars().map(|_| i as f64));
        }
        previous = key;
    }
    let mut words = vec![];
    let x = |step: f64| (l as f64 + (r - l) as f64 * (step / length).clamp(0., 1.)) / w as f64;
    let bounds = |left: f64, right: f64| {
        if region.slope == 0. {
            BoundingBox {
                corners: None,
                center_x: (left + right) / 2.,
                center_y: (t + b) as f64 / (2. * h as f64),
                width: right - left,
                height: (b - t) as f64 / h as f64,
            }
        } else {
            let middle = (r + l) as f64 / 2.;
            let top = ((t + b) as f64 - region.line_height as f64) / 2.;
            let top_at = |x: f64| (top + region.slope * (x * w as f64 - middle)) / h as f64;
            let thickness = region.line_height as f64 / h as f64;
            BoundingBox::from_corners([
                [left, top_at(left)],
                [right, top_at(right)],
                [right, top_at(right) + thickness],
                [left, top_at(left) + thickness],
            ])
        }
    };
    for (start, end) in word_spans(&full_text, "tr") {
        let left = x(positions[start] - 0.5);
        let right = x(positions[end - 1] + 1.5);
        if right > left {
            words.push(Word {
                text: full_text.chars().skip(start).take(end - start).collect(),
                source_start: Some(start as isize),
                bounds: Some(bounds(left, right)),
            });
        }
    }
    let first = words.first()?.bounds?;
    let last = words.last()?.bounds?;
    Some(Paragraph {
        full_text,
        words,
        bounds: Some(bounds(
            first.center_x - first.width / 2.,
            last.center_x + last.width / 2.,
        )),
        is_vertical: false,
        source_lines: vec![],
    })
}

fn group(lines: Vec<Paragraph>, aspect: f64) -> Vec<Paragraph> {
    let mut groups: Vec<(Paragraph, BoundingBox)> = vec![];
    for line in lines {
        let b = line.bounds.unwrap();
        let top = b.center_y - b.height / 2.;
        let left = b.center_x - b.width / 2.;
        let candidate = groups
            .iter_mut()
            .filter_map(|(p, a)| {
                let prior = a.center_y - a.height / 2.;
                let gap = top - prior - a.height;
                let align = (left - (a.center_x - a.width / 2.)).abs() * aspect;
                let overlap = (left + b.width).min(a.center_x + a.width / 2.)
                    - left.max(a.center_x - a.width / 2.);
                let min = a.height.min(b.height);
                ((0.65..=1.55).contains(&(b.height / a.height))
                    && top - prior >= 0.6 * min
                    && gap >= -0.2 * min
                    && gap <= 1.1 * b.height.max(a.height)
                    && overlap >= 0.5 * a.width.min(b.width)
                    && align <= (2. * b.height).max(0.25 * a.width.max(b.width) * aspect))
                .then_some((gap.abs() + align, p, a))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, p, last)) = candidate {
            *last = b;
            let offset = p.full_text.chars().count() as isize + 1;
            p.full_text.push('\n');
            p.full_text.push_str(&line.full_text);
            p.words.extend(line.words.into_iter().map(|mut word| {
                word.source_start = word.source_start.map(|n| n + offset);
                word
            }));
            let a = p.bounds.unwrap();
            let x = left.min(a.center_x - a.width / 2.);
            let y = top.min(a.center_y - a.height / 2.);
            let width = (left + b.width).max(a.center_x + a.width / 2.) - x;
            let height = (top + b.height).max(a.center_y + a.height / 2.) - y;
            p.bounds = Some(BoundingBox {
                corners: None,
                center_x: x + width / 2.,
                center_y: y + height / 2.,
                width,
                height,
            });
        } else {
            groups.push((line, b));
        }
    }
    groups.into_iter().map(|(p, _)| p).collect()
}

#[test]
fn accents_and_wrapped_lines_preserve_unicode_offsets() {
    let alphabet = ["", "Ç", "o", "k", " ", "ı", "l"].map(str::to_owned);
    let line = |y| {
        decode(
            [1, 1, 2, 3, 4, 5, 6, 5, 3].into_iter(),
            &alphabet,
            9.,
            &Region { bounds: [10, y, 190, y + 20], slope: 0., line_height: 20 },
            [240, 100],
        )
        .unwrap()
    };
    let mut paragraphs = group(vec![line(4), line(30), line(78)], 2.4);
    assert_eq!(paragraphs.len(), 2);
    let p = paragraphs.remove(0);
    assert_eq!(p.full_text, "Çok ılık\nÇok ılık");
    assert_eq!(
        p.words
            .iter()
            .map(|w| w.source_start.unwrap())
            .collect::<Vec<_>>(),
        [0, 4, 9, 13]
    );
}

#[test]
fn tilted_crop_keeps_pointer_columns_and_separates_lines() {
    let mut scores = vec![0.; 80 * 90];
    let mut image = image::RgbaImage::new(80, 90);
    for x in 10..70 {
        for y in (10 + x / 3..18 + x / 3).chain(65..73) {
            scores[y * 80 + x] = 1.;
            image.put_pixel(x as u32, y as u32, image::Rgba([x as u8, 255, 255, 255]));
        }
    }
    let regions = regions(&scores, 80, 90, 80, 90);
    assert_eq!(regions.len(), 2);
    assert_eq!(regions[1].slope, 0.);
    let tilted = &regions[0];
    let crop = tilted.crop(&image.into()).into_rgba8();
    assert!(crop.height() < tilted.bounds[3] - tilted.bounds[1]);
    for x in 10..70 {
        let pixel = crop.get_pixel(x - tilted.bounds[0], crop.height() / 2);
        assert_eq!(pixel.0, [x as u8, 255, 255, 255]);
    }
}

#[test]
fn detector_bounds_clip_to_the_source() {
    let mut scores = vec![0.; 32 * 16];
    for y in 0..8 {
        for x in 0..13 {
            scores[y * 32 + x] = 0.95;
        }
        for x in 20..32 {
            scores[y * 32 + x] = 0.4;
        }
    }
    let rects = regions(&scores, 32, 16, 320, 160);
    assert_eq!(rects.len(), 1);
    let [l, t, r, b] = rects[0].bounds;
    assert_eq!([l, t], [0, 0]);
    assert!(r > 130 && r <= 320 && b > 80 && b <= 160);
}
