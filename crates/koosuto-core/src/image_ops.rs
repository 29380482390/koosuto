use crate::db::AppSettings;
use image::{Rgba, RgbaImage};

pub fn normalize_upscale_mode(mode: &str) -> &'static str {
    match mode.trim().to_ascii_lowercase().as_str() {
        "crisp" | "shader" => "crisp",
        "ai" | "neural" | "realcugan" => "ai",
        _ => "off",
    }
}

/// Scanner margin percentages in top, right, bottom, left order.
pub fn auto_trim(image: &RgbaImage) -> [f32; 4] {
    let (width, height) = image.dimensions();
    if width.min(height) < 40 {
        return [0.; 4];
    }
    let scale = (220. / width.max(height) as f32).min(1.0);
    let dim = |v| ((v as f32 * scale).round() as u32).max(24);
    let (w, h) = (dim(width), dim(height));
    let sample = |x: u32, y: u32| image.get_pixel(x * width / w, y * height / h);
    let border = |p: &Rgba<u8>, white| {
        p[3] < 20
            || p.0[..3]
                .iter()
                .all(|&v| if white { v >= 236 } else { v <= 18 })
    };
    let corners = [
        sample(0, 0),
        sample(w - 1, 0),
        sample(0, h - 1),
        sample(w - 1, h - 1),
    ];
    let Some(white) = [true, false]
        .into_iter()
        .find(|&white| corners.iter().filter(|p| border(p, white)).count() >= 3)
    else {
        return [0.; 4];
    };
    let scan = |horizontal: bool, reverse: bool| {
        let (depth, span) = if horizontal { (h, w) } else { (w, h) };
        let n = (0..depth * 16 / 100)
            .take_while(|&i| {
                let i = if reverse { depth - i - 1 } else { i };
                let count = (0..span)
                    .filter(|&j| {
                        border(
                            if horizontal {
                                sample(j, i)
                            } else {
                                sample(i, j)
                            },
                            white,
                        )
                    })
                    .count();
                count as u32 * 1000 >= 965 * span
            })
            .count();
        let pct = n as f32 * 100. / depth as f32;
        if pct < 1.2 {
            0.
        } else {
            ((pct - 0.5) * 10.).round() / 10.
        }
    };
    [
        scan(true, false),
        scan(false, true),
        scan(true, true),
        scan(false, false),
    ]
}

/// Four-neighbour unsharp mask clamped to the local range to avoid halos on line art.
/// Uses flat row slices + fixed-point integer math (zero bounds checks or float casts per pixel).
pub fn crisp(image: &RgbaImage, strength: f32) -> RgbaImage {
    let strength = strength.clamp(0., 1.);
    let (w, h) = image.dimensions();
    let mut out = image.clone();
    if w < 3 || h < 3 || strength <= 0.001 {
        return out;
    }
    let scale_fp = (strength * 256.0).round() as i32;
    let src = image.as_raw();
    let dst = out.as_mut();
    let stride = (w as usize) * 4;

    for y in 1..(h as usize - 1) {
        let prev_row = &src[(y - 1) * stride..y * stride];
        let curr_row = &src[y * stride..(y + 1) * stride];
        let next_row = &src[(y + 1) * stride..(y + 2) * stride];
        let out_row = &mut dst[y * stride..(y + 1) * stride];

        for x in 1..(w as usize - 1) {
            let base = x * 4;
            let left = base - 4;
            let right = base + 4;
            for c in 0..3 {
                let center = curr_row[base + c] as i32;
                let l = curr_row[left + c] as i32;
                let r = curr_row[right + c] as i32;
                let u = prev_row[base + c] as i32;
                let d = next_row[base + c] as i32;
                let lo = center.min(l).min(r).min(u).min(d);
                let hi = center.max(l).max(r).max(u).max(d);
                // delta = center - (l + r + u + d) / 4  =>  (4 * center - sum) * scale_fp / 1024
                let diff4 = (center << 2) - (l + r + u + d);
                let sharpened = center + ((diff4 * scale_fp + 512) >> 10);
                out_row[base + c] = sharpened.clamp(lo, hi) as u8;
            }
        }
    }
    out
}

pub fn color_lut(settings: &AppSettings) -> [[u8; 3]; 256] {
    let dim = if settings.reader_white_dim_enabled {
        settings.reader_white_dim_strength.min(100) as f32
    } else {
        0.
    };
    let brightness = settings.reader_brightness as f32 * (1. - dim * 0.0055) / 100.;
    let contrast = settings.reader_contrast as f32 * (1. + dim * 0.0022) / 100.;
    let tint = match settings.reader_white_dim_tint.as_str() {
        "warm" => 0.35,
        "sepia" => 0.75,
        _ => 0.,
    };
    let warmth = (settings.reader_warmth as f32 + dim * tint).min(100.) / 100.;
    std::array::from_fn(|i| {
        let level = (i as f32 * brightness - 127.5) * contrast + 127.5;
        [0.12, 0., -0.24].map(|shift| (level * (1. + warmth * shift)).round().clamp(0., 255.) as u8)
    })
}

pub fn apply_lut(image: &mut RgbaImage, lut: &[[u8; 3]; 256]) {
    for p in image.pixels_mut() {
        for c in 0..3 {
            p[c] = lut[p[c] as usize][c];
        }
    }
}

/// Dominant saturated hue in 20-degree buckets, adjusted for the theme's contrast.
pub fn cover_accent(image: &RgbaImage, light: bool) -> Option<[u8; 3]> {
    if image.is_empty() {
        return None;
    }
    let mut bins = [[0f32; 4]; 18];
    for y in 0..36 {
        for x in 0..24 {
            let pixel = image[(x * image.width() / 24, y * image.height() / 36)];
            if pixel[3] < 180 {
                continue;
            }
            let [r, g, b, _] = pixel.0.map(|v| v as f32 / 255.);
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let d = max - min;
            let l = (max + min) * 0.5;
            if d == 0. || !(0.1..=0.9).contains(&l) {
                continue;
            }
            let s = d / (1. - (2. * l - 1.).abs());
            if s < 0.14 {
                continue;
            }
            let h = if max == r {
                ((g - b) / d).rem_euclid(6.)
            } else if max == g {
                2. + (b - r) / d
            } else {
                4. + (r - g) / d
            };
            let weight = s * s * (1. - (l - 0.52).abs() * 1.05);
            let bin = &mut bins[((h * 3.) as usize).min(17)];
            for (v, sample) in bin.iter_mut().zip([1., h, s, l]) {
                *v += sample * weight;
            }
        }
    }
    let [weight, h, s, l] = bins.into_iter().max_by(|a, b| a[0].total_cmp(&b[0]))?;
    if weight <= 0.005 {
        return None;
    }
    let h = h / weight;
    let l = if light {
        (l / weight * 0.82).clamp(0.35, 0.45)
    } else {
        (l / weight).clamp(0.58, 0.68)
    };
    let s = (s / weight).clamp(if light { 0.42 } else { 0.36 }, 0.68);
    Some([0., 4., 2.].map(|offset| {
        let k = (h + offset) % 6.;
        let v = l - s * l.min(1. - l) * (k - 1.5).min(4.5 - k).mul_add(2., 0.).clamp(-1., 1.);
        (v * 255.).round() as u8
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanner_edges_are_bounded_and_leave_padding() {
        let page = RgbaImage::from_fn(100, 100, |x, y| {
            if (10..95).contains(&x) && (8..80).contains(&y) {
                Rgba([90; 4])
            } else {
                Rgba([255; 4])
            }
        });
        assert_eq!(auto_trim(&page), [7.5, 4.5, 15.5, 9.5]);
    }

    #[test]
    fn color_and_sharpness_preserve_alpha() {
        let mut img = RgbaImage::from_pixel(3, 3, Rgba([40, 40, 40, 128]));
        img[(1, 1)] = Rgba([130, 130, 130, 128]);
        img[(1, 2)] = Rgba([255; 4]);
        let sharpened = crisp(&img, 0.8);
        assert!(sharpened[(1, 1)][0] > 130);
        assert_eq!(sharpened[(1, 1)][3], 128);
        let mut cfg = AppSettings::default();
        let orig = img.clone();
        apply_lut(&mut img, &color_lut(&cfg));
        assert_eq!(orig, img);
        cfg.reader_white_dim_enabled = true;
        let white = color_lut(&cfg)[255];
        assert!(white[0] < 255 && white[0] > white[2]);
    }

    #[test]
    fn palette_ignores_grayscale_and_adapts_to_light_mode() {
        let gray = RgbaImage::from_pixel(12, 18, Rgba([120, 120, 120, 255]));
        assert_eq!(cover_accent(&gray, false), None);
        let red = RgbaImage::from_pixel(12, 18, Rgba([255, 0, 0, 255]));
        let dark = cover_accent(&red, false).unwrap();
        assert!(dark[0] > dark[1] && dark[0] > cover_accent(&red, true).unwrap()[0]);
    }
}
