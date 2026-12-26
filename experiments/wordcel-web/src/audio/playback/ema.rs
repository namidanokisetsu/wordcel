use super::{Path, Result};

#[cfg(any(windows, target_os = "macos"))]
use {
    normalizer_tr::{AmbiguityPolicy, NormalizeOptions, Normalizer},
    ort::{session::Session, value::Tensor},
    regex::Regex,
    std::sync::LazyLock,
    unicode_normalization::UnicodeNormalization,
};

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) struct Voice;

#[cfg(not(any(windows, target_os = "macos")))]
impl Voice {
    pub(super) fn open(_resources: &Path) -> Result<Self> {
        Err("EMA Lightning is unavailable.".into())
    }
    pub(super) fn speak(&mut self, _: &str, _: impl Fn() -> bool) -> Result<Vec<u8>> {
        Err("EMA Lightning is unavailable.".into())
    }
}

pub(super) fn available(_resources: &Path) -> bool {
    #[cfg(any(windows, target_os = "macos"))]
    {
        crate::ocr::paddle::runtime_for_resources(_resources).is_file()
            && ["text", "sound", "decode"]
                .iter()
                .all(|stage| _resources.join(format!("ema/ema_{stage}.onnx")).is_file())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}

#[cfg(any(windows, target_os = "macos"))]
const ALPHABET: &str = " !\"%&'(),-./:;?abcdefghijklmnopqrstuvwxyzçöüğış";
#[cfg(any(windows, target_os = "macos"))]
const RATE: usize = 48000;
#[cfg(any(windows, target_os = "macos"))]
const HOP: usize = 1920;

#[cfg(any(windows, target_os = "macos"))]
pub(super) struct Voice {
    normalizer: Normalizer,
    text: Session,
    sound: Session,
    decode: Session,
}

#[cfg(any(windows, target_os = "macos"))]
impl Voice {
    pub(super) fn open(resources: &Path) -> Result<Self> {
        if !available(resources) {
            return Err("EMA Lightning is unavailable.".into());
        }
        crate::ocr::paddle::init_runtime_from(&crate::ocr::paddle::runtime_for_resources(
            resources,
        ))?;
        let path = resources.join("ema");
        let load = |stage| -> Result<Session> {
            Ok(Session::builder()?
                .with_intra_threads(3)?
                .with_inter_threads(1)?
                .with_intra_op_spinning(false)?
                .with_memory_pattern(false)?
                .commit_from_file(path.join(format!("ema_{stage}.onnx")))?)
        };
        Ok(Self {
            normalizer: Normalizer::new()?,
            text: load("text")?,
            sound: load("sound")?,
            decode: load("decode")?,
        })
    }

    pub(super) fn speak(&mut self, raw: &str, cancelled: impl Fn() -> bool) -> Result<Vec<u8>> {
        let cleaned = spoken_text(raw);
        let options = NormalizeOptions {
            ambiguity_policy: AmbiguityPolicy::Preserve,
            ..Default::default()
        };
        let normalized = self.normalizer.normalize(&cleaned, &options)?;
        let mut samples = Vec::new();
        let parts = pieces(normalized.normalized_text());
        let isolated = parts.len() == 1;
        for part in parts {
            if cancelled() {
                return Err("Playback cancelled.".into());
            }
            if !samples.is_empty() {
                samples.resize(samples.len() + RATE / 8, 0.);
            }
            samples.extend(self.render(&part, isolated, &cancelled)?);
        }
        if samples.is_empty() {
            return Err("No Turkish text to read.".into());
        }
        Ok(wav(&samples))
    }

    fn render(
        &mut self,
        part: &[char],
        isolated: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<f32>> {
        let isolated =
            isolated && part.len() <= 4 && part[..part.len() - 1].iter().all(|c| c.is_alphabetic());
        let padded: Vec<char>;
        let part = if isolated {
            padded = "şimdi. "
                .chars()
                .chain(part[..part.len() - 1].iter().copied())
                .chain(". tamam.".chars())
                .collect();
            &padded
        } else {
            part
        };
        let n = part.len();
        let mut word = 0;
        let mut start = 0;
        let mut words = Vec::with_capacity(n);
        let mut starts = Vec::with_capacity(n);
        let mut ids = Vec::with_capacity(n);
        for (i, character) in part.iter().enumerate() {
            if i > 0 && part[i - 1] == ' ' {
                word += 1;
                start = i;
            }
            ids.push(ALPHABET.chars().position(|c| c == *character).unwrap() as i64 + 2);
            words.push(word as i64);
            starts.push(start as i64);
        }
        let mask = Tensor::from_array(([1, n], vec![true; n]))?;
        let features = self
            .text
            .run(ort::inputs!["ids" => Tensor::from_array(([1,n], ids))?, "mask" => &mask])?;
        let (_, durations) = features[1].try_extract_tensor::<f32>()?;
        if durations.len() != n {
            return Err("Unexpected EMA duration shape.".into());
        }
        let speed = if isolated {
            0.80
        } else if word == 0 && n <= 6 {
            0.78
        } else {
            1.0
        };
        let durations: Vec<_> = durations.iter().map(|value| value / speed).collect();
        let mut totals = vec![0.; word + 1];
        for (&word, &duration) in words.iter().zip(&durations) {
            totals[word as usize] += duration;
        }
        let counts: Vec<_> = totals
            .iter()
            .map(|total| total.round().clamp(1., 250.) as usize)
            .collect();
        let frames: usize = counts.iter().sum();
        let mut frame_words = Vec::with_capacity(frames);
        let mut frame_positions = Vec::with_capacity(frames);
        for (word, &count) in counts.iter().enumerate() {
            for frame in 0..count {
                frame_words.push(word as i64);
                frame_positions.push(frame as f32 / count as f32);
            }
        }
        if cancelled() {
            return Err("Playback cancelled.".into());
        }
        let latent = self.sound.run(ort::inputs![
            "h" => &features[0], "mask" => &mask,
            "dur" => Tensor::from_array(([1,n], durations))?,
            "cw" => Tensor::from_array(([1,n], words))?,
            "wstart" => Tensor::from_array(([1,n], starts))?,
            "fw" => Tensor::from_array(([1,frames], frame_words))?,
            "fp" => Tensor::from_array(([1,frames], frame_positions))?,
            "fmask" => Tensor::from_array(([1,frames], vec![true;frames]))?,
            "noise" => Tensor::from_array(([1,4,frames,64], noise(4 * frames * 64)))?,
        ])?;
        let (shape, z) = latent[0].try_extract_tensor::<f32>()?;
        if shape.len() != 3 || shape[0] != 1 || shape[1] != frames as i64 || shape[2] <= 0 {
            return Err("Unexpected EMA frame shape.".into());
        }
        let channels = shape[2] as usize;
        let mut audio = Vec::with_capacity(frames * HOP);
        let mut start: usize = 0;
        while start < frames {
            if cancelled() {
                return Err("Playback cancelled.".into());
            }
            let mut end = (start + if start == 0 { 20 } else { 36 }).min(frames);
            if frames - end <= 8 {
                end = frames;
            }
            let left = start.saturating_sub(8);
            let right = (end + 8).min(frames);
            let window = self.decode.run(ort::inputs![
                "lengths" => Tensor::from_array(([1], vec![(right-left) as i64]))?,
                "z" => Tensor::from_array(([1,right-left,channels], z[left*channels..right*channels].to_vec()))?,
            ])?;
            let (_, samples) = window[0].try_extract_tensor::<f32>()?;
            audio.extend_from_slice(
                samples
                    .get((start - left) * HOP..(end - left) * HOP)
                    .ok_or("Unexpected EMA audio shape.")?,
            );
            start = end;
        }
        if isolated {
            let first = counts[0] * HOP;
            let last = first + counts[1] * HOP;
            let from = quiet_point(&audio, first.saturating_sub(4 * HOP), first);
            let to = quiet_point(
                &audio,
                (first + HOP).max(last.saturating_sub(4 * HOP)),
                last,
            );
            audio = audio[from..to].to_vec();
            let fade = (RATE / 200).min(audio.len() / 2);
            let end = audio.len() - 1;
            for i in 0..fade {
                audio[i] *= i as f32 / fade as f32;
                audio[end - i] *= i as f32 / fade as f32;
            }
        }
        Ok(audio)
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn spoken_text(raw: &str) -> String {
    static RULES: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        [
            (r"[►▶→•‣]+", " "),
            (r"^\s*[>›]+\s*", ""),
            (r"\([IVX]+\)", " "),
            (r"^\s*\([^()]*:[^()]*\)\s*", ""),
            (r"(?i)\bvb\.(\s|$)", "ve benzeri${1}"),
            (r"(?i)\bvs\.(\s|$)", "vesaire${1}"),
            (r"(?i)\bbk\.(\s|$)", "bakınız${1}"),
            (r#"[“”‘«»"`]"#, ""),
            (r"[\[\]{}()]", " "),
            (r"\s+/\s+|\s+[<>-]\s+|[—–]", ", "),
            (r"(\p{L})/(\p{L})", "${1}, ${2}"),
            (r"…+|\.{2,}", ", "),
            (r"([^\d])[:;]|:([^\d])", "${1}, ${2}"),
            (r"\s+([,!.?])", "$1"),
            (r"([.!?]),\s*", "$1 "),
            (r"(,\s*)+", ", "),
            (r"^[,\s-]+|[,\s-]+$", ""),
            (r"\s+", " "),
        ]
        .into_iter()
        .map(|(pattern, substitute)| (Regex::new(pattern).unwrap(), substitute))
        .collect()
    });
    let mut cleaned = raw
        .nfc()
        .collect::<String>()
        .replace('\u{00a0}', " ")
        .replace('\u{00ad}', "")
        .replace('’', "'");
    for (rule, substitute) in RULES.iter() {
        if let std::borrow::Cow::Owned(value) = rule.replace_all(&cleaned, *substitute) {
            cleaned = value;
        }
    }
    cleaned
}

#[cfg(any(windows, target_os = "macos"))]
fn pieces(text: &str) -> Vec<Vec<char>> {
    let cleaned: String = text
        .chars()
        .flat_map(|c| match c {
            'I' => 'ı'.to_lowercase(),
            'İ' => 'i'.to_lowercase(),
            c => c.to_lowercase(),
        })
        .map(|c| match c {
            'â' => 'a',
            'î' => 'i',
            'û' => 'u',
            '’' => '\'',
            '…' => '.',
            c if ALPHABET.contains(c) => c,
            _ => ' ',
        })
        .collect();
    let cleaned: Vec<char> = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .collect();
    let mut remaining = cleaned.as_slice();
    let mut parts = Vec::new();
    while !remaining.is_empty() {
        let mut end = remaining.len().min(180);
        if end < remaining.len() {
            if let Some(clause) = remaining[..end]
                .windows(2)
                .rposition(|pair| pair == [',', ' '])
                .filter(|i| *i >= 40)
            {
                end = clause + 1;
            } else if let Some(space) = remaining[..=end]
                .iter()
                .rposition(|&c| c == ' ')
                .filter(|&i| i > 0)
            {
                end = space;
            }
        }
        if let Some(stop) = remaining[..end]
            .windows(2)
            .position(|pair| ".!?".contains(pair[0]) && pair[1] == ' ')
        {
            end = stop + 1;
        }
        let mut part = remaining[..end].to_vec();
        while part.last().is_some_and(|&c| " ,;:-".contains(c)) {
            part.pop();
        }
        if part.iter().any(|c| c.is_alphabetic()) {
            if !".!?".contains(*part.last().unwrap()) {
                part.push('.');
            }
            parts.push(part);
        }
        remaining = &remaining[end..];
        if remaining.first() == Some(&' ') {
            remaining = &remaining[1..];
        }
    }
    parts
}

// Match the Android export's seeded Gaussian input.
#[cfg(any(windows, target_os = "macos"))]
fn noise(size: usize) -> Vec<f32> {
    const MULTIPLIER: u64 = 0x5deece66d;
    let mut state = 42 ^ MULTIPLIER;
    let mut bits = |n| {
        state = (state.wrapping_mul(MULTIPLIER) + 11) & ((1 << 48) - 1);
        state >> (48 - n)
    };
    let mut uniform = || (((bits(26) << 27) + bits(27)) as f64 / (1u64 << 53) as f64) * 2. - 1.;
    let mut values = Vec::with_capacity(size);
    while values.len() < size {
        let (a, b) = (uniform(), uniform());
        let radius = a * a + b * b;
        if radius > 0. && radius < 1. {
            let factor = (-2. * radius.ln() / radius).sqrt();
            values.extend([(a * factor) as f32, (b * factor) as f32]);
        }
    }
    values
}

#[cfg(any(windows, target_os = "macos"))]
fn quiet_point(audio: &[f32], start: usize, end: usize) -> usize {
    let half = RATE / 100;
    (start.max(half)..=end.min(audio.len().saturating_sub(half)))
        .step_by(half / 2)
        .min_by(|&a, &b| {
            let energy = |center: usize| {
                audio[center - half..center + half]
                    .iter()
                    .map(|sample| sample * sample)
                    .sum::<f32>()
            };
            energy(a).total_cmp(&energy(b))
        })
        .unwrap_or(end)
}

#[cfg(any(windows, target_os = "macos"))]
fn wav(samples: &[f32]) -> Vec<u8> {
    let bytes = (samples.len() * 2) as u32;
    let mut output = Vec::with_capacity(bytes as usize + 44);
    output.extend(b"RIFF");
    output.extend((bytes + 36).to_le_bytes());
    output.extend(b"WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00");
    output.extend((RATE as u32).to_le_bytes());
    output.extend((RATE as u32 * 2).to_le_bytes());
    output.extend(b"\x02\x00\x10\x00data");
    output.extend(bytes.to_le_bytes());
    let gain = speech_gain(samples);
    for &sample in samples {
        let sample = if sample.is_finite() {
            sample * gain
        } else {
            0.
        };
        let magnitude = sample.abs();
        let level = if magnitude > 0.7 {
            let excess = magnitude - 0.7;
            (0.7 + 0.25 * (excess / (0.25 + excess))).copysign(sample)
        } else {
            sample
        };
        output.extend(((level * i16::MAX as f32) as i16).to_le_bytes());
    }
    output
}

fn speech_gain(samples: &[f32]) -> f32 {
    // Match Android's active-speech target without amplifying pauses.
    let frames: Vec<_> = samples
        .chunks(RATE / 50)
        .map(|frame| {
            frame
                .iter()
                .filter(|s| s.is_finite())
                .map(|s| s * s)
                .sum::<f32>()
                / frame.len() as f32
        })
        .collect();
    let peak = frames.iter().copied().fold(0., f32::max);
    let gate = (peak * 0.01).max(0.000001);
    let (energy, count) = frames
        .into_iter()
        .filter(|power| *power >= gate)
        .fold((0., 0), |(sum, count), power| (sum + power, count + 1));
    if count == 0 {
        1.
    } else {
        (0.16 / (energy / count as f32).sqrt()).min(8.)
    }
}

#[test]
fn speech_gain_ignores_pauses_and_caps_boost() {
    let mut signal = vec![0.05; RATE / 50];
    signal.resize(RATE, 0.);
    assert!((speech_gain(&signal) - 3.2).abs() < 0.01);
    assert_eq!(speech_gain(&[0.005]), 8.);
    assert_eq!(speech_gain(&[0.; 240]), 1.);
    assert!(speech_gain(&[0.5]) < 1.);
}
