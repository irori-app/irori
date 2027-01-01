//! CPU filters for magnifying tiny icons once on a thumbnail cache miss.
use image::{Rgba, RgbaImage};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Style {
    Pixel,
    Graphic,
    Photo,
}

fn luma(p: &Rgba<u8>) -> i32 {
    (i32::from(p[0]) * 3 + i32::from(p[1]) * 6 + i32::from(p[2])) / 10
}

// Require exact, repeated palette entries for pixel art. JPEG icons with
// apparently flat fills usually have many near-identical colours instead.
pub(super) fn classify(src: &RgbaImage) -> Style {
    let mut palette = [Rgba([0; 4]); 32];
    let mut colours = 0;
    let mut exact = 0;
    let mut soft_alpha = false;
    let mut flat = 0;
    let mut contrast = 0;
    let mut n = 0;
    for (x, y, p) in src.enumerate_pixels() {
        if p[3] != 255 {
            soft_alpha |= p[3] != 0;
            continue;
        }
        if let Some(used) = palette.get(..colours)
            && !used.contains(p)
        {
            if let Some(slot) = palette.get_mut(colours) {
                *slot = *p;
            }
            colours += 1;
        }
        for q in [
            src.get_pixel(x.saturating_sub(1), y),
            src.get_pixel(x, y.saturating_sub(1)),
        ] {
            if q[3] != 255 {
                continue;
            }
            let diff = luma(p).abs_diff(luma(q));
            n += 1;
            exact += i32::from(p == q);
            flat += i32::from(diff < 8);
            contrast += i32::from(diff > 60);
        }
    }
    if !soft_alpha && (2..=32).contains(&colours) && exact * 5 > n * 3 && contrast * 20 > n {
        Style::Pixel
    } else if (flat * 2 >= n && contrast * 20 > n) || (flat * 5 > n * 2 && contrast * 8 > n) {
        Style::Graphic
    } else {
        Style::Photo
    }
}

// Suppress small compression fluctuations in flat areas at source size.
// Exclude neighbours across colour or alpha boundaries.
pub(super) fn denoise(src: &mut RgbaImage) {
    let input = src.clone();
    for y in 1..src.height() - 1 {
        for x in 1..src.width() - 1 {
            let p = src.get_pixel_mut(x, y);
            if p[3] != 255 {
                continue;
            }
            let mut sum = [0i32; 3];
            for q in [
                input.get_pixel(x - 1, y),
                input.get_pixel(x + 1, y),
                input.get_pixel(x, y - 1),
                input.get_pixel(x, y + 1),
            ] {
                if q[3] == 255 && (0..3).all(|c| p[c].abs_diff(q[c]) <= 18) {
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += i32::from(q[c]) - i32::from(p[c]);
                    }
                }
            }
            for (c, s) in sum.into_iter().enumerate() {
                p[c] = (i32::from(p[c]) + s / 7) as u8;
            }
        }
    }
}

// Smooth along edges first, then steepen colour transitions toward one
// of the two endpoints of the normal. One weight for all three channels
// keeps hues together. Convex interpolation cannot overshoot either end.
pub(super) fn refine(image: &mut RgbaImage, style: Style, source_side: u32) {
    let (w, h) = image.dimensions();
    let r = (w.max(h) / source_side).clamp(1, 3);
    if w <= 2 * r || h <= 2 * r {
        return;
    }
    let src = image.clone();
    let graphic = style == Style::Graphic;
    for y in r..h - r {
        for x in r..w - r {
            let p = image.get_pixel_mut(x, y);
            if p[3] != 255 {
                continue;
            }
            let l = src.get_pixel(x - r, y);
            let t = src.get_pixel(x, y - r);
            let b = src.get_pixel(x, y + r);
            let right = src.get_pixel(x + r, y);
            let gx = luma(right) - luma(l);
            let gy = luma(b) - luma(t);
            if gx.abs().max(gy.abs()) < 10 {
                continue;
            }
            let (a, b, u, v) = if gx.abs() > 2 * gy.abs() {
                (l, right, src.get_pixel(x, y - 1), src.get_pixel(x, y + 1))
            } else if gy.abs() > 2 * gx.abs() {
                (t, b, src.get_pixel(x - 1, y), src.get_pixel(x + 1, y))
            } else if gx.signum() == gy.signum() {
                (
                    src.get_pixel(x - r, y - r),
                    src.get_pixel(x + r, y + r),
                    src.get_pixel(x - 1, y + 1),
                    src.get_pixel(x + 1, y - 1),
                )
            } else {
                (
                    src.get_pixel(x - r, y + r),
                    src.get_pixel(x + r, y - r),
                    src.get_pixel(x - 1, y - 1),
                    src.get_pixel(x + 1, y + 1),
                )
            };
            if [a, b, u, v].iter().any(|q| q[3] != 255) {
                continue;
            }
            let (lo, hi) = if luma(a) < luma(b) { (a, b) } else { (b, a) };
            let low = luma(lo);
            let high = luma(hi);
            let range = high - low;
            if range < 24 {
                continue;
            }
            let centre = luma(p);
            let aligned = (luma(u) - centre).abs() + (luma(v) - centre).abs();
            let tangent = if graphic {
                (range / 2 - aligned).clamp(0, 32)
            } else {
                0
            };
            let light = centre + ((luma(u) + luma(v) - 2 * centre) * tangent) / 128;
            let offset = 2 * light - low - high;
            if light <= low || light >= high {
                continue;
            }
            let target = if offset > 0 { hi } else { lo };
            // Fixed-point gains for clean contours versus textured images.
            let strength = if graphic { 356 } else { 184 };
            let weight = (offset.abs() * strength / range).min(176);
            for c in 0..3 {
                let value = i32::from(p[c]);
                let mid = value + (i32::from(u[c]) + i32::from(v[c]) - 2 * value) * tangent / 128;
                let delta = ((i32::from(target[c]) - mid) * weight / 256).clamp(-36, 36);
                p[c] = (mid + delta) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(v: u8) -> Rgba<u8> {
        Rgba([v, v, v, 255])
    }

    #[test]
    fn separates_flat_graphics_from_textures_and_ignores_soft_alpha_for_pixel_art() {
        let texture = RgbaImage::from_fn(32, 32, |x, y| grey(((x * 31 + y * 71) % 256) as u8));
        assert_eq!(classify(&texture), Style::Photo);
        let shadows = RgbaImage::from_fn(32, 32, |x, y| grey((x + y) as u8));
        assert_eq!(classify(&shadows), Style::Photo);
        let mut bars =
            RgbaImage::from_fn(32, 32, |x, _| grey(if (x / 4) % 2 == 0 { 16 } else { 240 }));
        assert_eq!(classify(&bars), Style::Pixel);
        bars.put_pixel(1, 1, Rgba([0, 0, 0, 128]));
        assert_eq!(classify(&bars), Style::Graphic);
    }

    #[test]
    fn denoise_limits_flat_noise_without_crossing_transparency_or_strokes() {
        let mut img = RgbaImage::from_pixel(8, 8, grey(80));
        img.put_pixel(2, 2, grey(94));
        img.put_pixel(4, 4, grey(230));
        img.put_pixel(5, 5, Rgba([64, 64, 64, 0]));
        denoise(&mut img);
        assert_eq!(img.get_pixel(2, 2), &grey(86));
        assert_eq!(img.get_pixel(4, 4), &grey(230));
        assert_eq!(img.get_pixel(5, 5), &Rgba([64, 64, 64, 0]));
        assert_eq!(img.get_pixel(5, 4), &grey(80));
    }

    #[test]
    fn low_contrast_areas_stay_flat_and_photos_receive_less_sharpening() {
        let mut graphic = RgbaImage::from_fn(32, 32, |x, _| {
            grey(match x {
                0..=14 => 15,
                15 => 65,
                16 => 160,
                _ => 230,
            })
        });
        let mut photo = graphic.clone();
        refine(&mut graphic, Style::Graphic, 16);
        refine(&mut photo, Style::Photo, 16);
        assert!(graphic.get_pixel(15, 10)[0] < photo.get_pixel(15, 10)[0]);
        assert!(photo.get_pixel(15, 10)[0] < 65);
        for img in [graphic, photo] {
            assert_eq!(img.get_pixel(9, 9), &grey(15));
            assert!(img.pixels().all(|p| (15..=230).contains(&p[0])
                && p[0] == p[1]
                && p[1] == p[2]
                && p[3] == 255));
        }
    }
}
