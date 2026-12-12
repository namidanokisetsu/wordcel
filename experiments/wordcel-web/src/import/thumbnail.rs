use image::{DynamicImage, Rgba, RgbaImage};

fn bounds(w: u32, h: u32) -> (u32, u32) {
    let aspect = w as f64 / h as f64;
    let closest = |n: f64, error: fn(f64, f64) -> f64| {
        let lower = n.floor().max(1.);
        let upper = n.ceil();
        (if error(upper, aspect) < error(lower, aspect) {
            upper
        } else {
            lower
        }) as u32
    };
    if aspect <= 1280. / 4096. {
        (closest(4096. * aspect, |x, a| (a - x / 4096.).abs()), 4096)
    } else {
        (1280, closest(1280. / aspect, |y, a| (a - 1280. / y).abs()))
    }
}

fn reduce(image: RgbaImage, dx: u32, dy: u32) -> RgbaImage {
    if (dx, dy) == (1, 1) {
        return image;
    }
    let (w, h) = image.dimensions();
    RgbaImage::from_fn(w.div_ceil(dx), h.div_ceil(dy), |x, y| {
        let mut sums = [0u64; 4];
        let mut n = 0;
        for row in y * dy..((y + 1) * dy).min(h) {
            for col in x * dx..((x + 1) * dx).min(w) {
                for (sum, c) in sums.iter_mut().zip(image.get_pixel(col, row).0) {
                    *sum += u64::from(c);
                }
                n += 1;
            }
        }
        // Pillow reduces boxes using a truncated fixed-point reciprocal.
        let reciprocal = (1u64 << 24) / n;
        Rgba(sums.map(|sum| (((sum + n / 2) * reciprocal) >> 24) as u8))
    })
}

// The reference quantizes each Catmull-Rom pass separately.
fn pass(image: RgbaImage, size: u32, extent: f64, horizontal: bool) -> RgbaImage {
    let (w, h) = image.dimensions();
    let source = if horizontal { w } else { h };
    if source == size && extent == size as f64 {
        return image;
    }
    let scale = extent / size as f64;
    let support = 2. * scale;
    const ONE: i64 = 1 << 22;
    let filters: Vec<_> = (0..size)
        .map(|p| {
            let center = (p as f64 + 0.5) * scale;
            let start = (center - support + 0.5) as u32;
            let end = ((center + support + 0.5) as u32).min(source);
            let kernel = |i: u32| {
                let t = ((i as f64 + 0.5 - center) / scale).abs();
                if t < 1. {
                    (1.5 * t - 2.5) * t * t + 1.
                } else if t < 2. {
                    ((-0.5 * t + 2.5) * t - 4.) * t + 2.
                } else {
                    0.
                }
            };
            let sum: f64 = (start..end).map(kernel).sum();
            (start..end)
                .map(|i| (i, (kernel(i) / sum * ONE as f64).round() as i64))
                .collect::<Vec<_>>()
        })
        .collect();
    let (width, height) = if horizontal { (size, h) } else { (w, size) };
    RgbaImage::from_fn(width, height, |x, y| {
        let mut sums = [ONE / 2; 4];
        for &(i, weight) in &filters[if horizontal { x } else { y } as usize] {
            let pixel = if horizontal {
                image.get_pixel(i, y)
            } else {
                image.get_pixel(x, i)
            };
            for (sum, c) in sums.iter_mut().zip(pixel.0) {
                *sum += i64::from(c) * weight;
            }
        }
        Rgba(sums.map(|v| (v / ONE).clamp(0, 255) as u8))
    })
}

pub fn thumbnail(image: DynamicImage) -> RgbaImage {
    let mut image = image.into_rgba8();
    let (w, h) = image.dimensions();
    if w <= 1280 && h <= 4096 {
        return image;
    }
    let (width, height) = bounds(w, h);
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        for c in &mut pixel.0[..3] {
            *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
        }
    }
    let dx = (w / width / 2).max(1);
    let dy = (h / height / 2).max(1);
    let small = reduce(image, dx, dy);
    let first = pass(small, width, w as f64 / dx as f64, true);
    let mut out = pass(first, height, h as f64 / dy as f64, false);
    for pixel in out.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        if alpha > 0 && alpha < 255 {
            for c in &mut pixel.0[..3] {
                *c = (u16::from(*c) * 255 / alpha).min(255) as u8;
            }
        }
    }
    out
}
