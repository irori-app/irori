//! CPU filters for magnifying tiny icons once on a thumbnail cache miss.
use image::{DynamicImage, Rgba, RgbaImage, imageops::FilterType};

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
fn denoise(src: &mut RgbaImage) {
    let input = src.clone();
    for y in 1..src.height() - 1 {
        for x in 1..src.width() - 1 {
            let p = src.get_pixel_mut(x, y);
            if p[3] != 255 {
                continue;
            }
            let mut sum = [0i32; 3];
            let mut edge = 0;
            let mut below = 0;
            let mut above = 0;
            let lum = luma(p);
            for q in [
                input.get_pixel(x - 1, y),
                input.get_pixel(x + 1, y),
                input.get_pixel(x, y - 1),
                input.get_pixel(x, y + 1),
            ] {
                if q[3] == 255 {
                    let diff = lum - luma(q);
                    below = below.max(diff);
                    above = above.max(-diff);
                    edge += diff.clamp(-64, 64);
                }
                if q[3] == 255 && (0..3).all(|c| p[c].abs_diff(q[c]) <= 18) {
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += i32::from(q[c]) - i32::from(p[c]);
                    }
                }
            }
            // Strengthen a transition only inside the local luminance range.
            // Never add a new extremum to a flat fill or to a thin stroke.
            let boost =
                (edge.signum() * (edge.abs() - 32).max(0) / 6).clamp(-below.min(12), above.min(12));
            for (c, s) in sum.into_iter().enumerate() {
                p[c] = (i32::from(p[c]) + s / 7 + boost).clamp(0, 255) as u8;
            }
        }
    }
}

fn premultiply(rgba: &mut RgbaImage) {
    for p in rgba.pixels_mut() {
        let a = u16::from(p[3]);
        for c in &mut p.0[..3] {
            *c = ((u16::from(*c) * a + 127) / 255) as u8;
        }
    }
}

fn unpremultiply(rgba: &mut RgbaImage) {
    for p in rgba.pixels_mut() {
        let a = u16::from(p[3]);
        for c in &mut p.0[..3] {
            *c = (u16::from(*c) * 255 + a / 2)
                .checked_div(a)
                .unwrap_or(0)
                .min(255) as u8;
        }
    }
}

// A separable four-tap cubic filter. Compute coordinates and signed weights
// once per column/row. Adjacent samples bound the result at sharp transitions.
#[derive(Clone, Copy)]
struct Tap {
    index: [usize; 4],
    weights: [i32; 4],
}

fn taps(input: usize, output: usize, style: Style) -> Vec<Tap> {
    let tension = if style == Style::Graphic { 0.58 } else { 0.82 };
    let step = input as f32 / output as f32;
    (0..output)
        .map(|i| {
            let pos = (i as f32 + 0.5) * step - 0.5;
            let base = pos.floor();
            let t = pos - base;
            let u = 1.0 - t;
            let index =
                [-1, 0, 1, 2].map(|d| (base as isize + d).clamp(0, input as isize - 1) as usize);
            let a = (-1024.0 * tension * t * u * u).round() as i32;
            let d = (-1024.0 * tension * u * t * t).round() as i32;
            // The two centre samples divide the residual weight symmetrically.
            let c = (1024.0 * t * t * (3.0 - 2.0 * t)).round() as i32 - a;
            Tap {
                index,
                weights: [a, 1024 - a - c - d, c, d],
            }
        })
        .collect()
}

#[inline]
fn sample([a, b, c, d]: [Rgba<u8>; 4], weights: [i32; 4]) -> Rgba<u8> {
    let [l, m, n, r] = weights;
    Rgba(std::array::from_fn(|k| {
        let p = i32::from(b[k]);
        let q = i32::from(c[k]);
        let value = (l * i32::from(a[k]) + m * p + n * q + r * i32::from(d[k]) + 512) >> 10;
        value.clamp(p.min(q), p.max(q)) as u8
    }))
}

// Only four horizontal scanlines are needed for any destination row.
// Retain their source-row indices across rows instead of enlarging a full
// floating-point intermediate image, even at high DPI.
fn resize(src: &RgbaImage, dw: usize, dh: usize, style: Style) -> RgbaImage {
    let xs = taps(src.width() as usize, dw, style);
    let ys = taps(src.height() as usize, dh, style);
    let mut out = RgbaImage::new(dw as u32, dh as u32);
    let mut lines: [Vec<Rgba<u8>>; 4] = std::array::from_fn(|_| Vec::with_capacity(dw));
    let mut ids = [usize::MAX; 4];
    for (row, tap) in out.rows_mut().zip(ys) {
        for y in tap.index {
            let slot = y % 4;
            if ids[slot] == y {
                continue;
            }
            ids[slot] = y;
            let dst = &mut lines[slot];
            dst.clear();
            dst.extend(xs.iter().map(|t| {
                sample(
                    t.index.map(|x| *src.get_pixel(x as u32, y as u32)),
                    t.weights,
                )
            }));
        }
        let [a, b, c, d] = tap.index.map(|y| &lines[y % 4]);
        for (x, p) in row.enumerate() {
            *p = sample([a[x], b[x], c[x], d[x]], tap.weights);
        }
    }
    out
}

pub(super) fn magnify(
    mut src: RgbaImage,
    width: u32,
    style: Style,
    transparent: bool,
) -> RgbaImage {
    if style == Style::Pixel {
        return DynamicImage::ImageRgba8(src)
            .resize(width, width, FilterType::Nearest)
            .into_rgba8();
    }
    denoise(&mut src);
    if transparent {
        premultiply(&mut src);
    }
    let (sw, sh) = src.dimensions();
    let longest = sw.max(sh);
    let scale = |v: u32| ((v * width + longest / 2) / longest).max(1) as usize;
    let (dw, dh) = (scale(sw), scale(sh));
    let mut result = resize(&src, dw, dh, style);
    if transparent {
        unpremultiply(&mut result);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(v: u8) -> Rgba<u8> {
        Rgba([v, v, v, 255])
    }

    #[test]
    fn preserves_thin_lines_and_does_not_add_ringing_to_flat_fills() {
        let src = RgbaImage::from_fn(9, 9, |x, _| {
            grey(match x {
                0..4 => 0,
                4 => 255,
                _ => 64,
            })
        });
        for style in [Style::Photo, Style::Graphic] {
            let out = magnify(src.clone(), 27, style, false);
            assert_eq!(*out.get_pixel(13, 13), grey(255));
            assert_eq!(*out.get_pixel(17, 13), grey(64));
            assert_eq!(*out.get_pixel(9, 13), grey(0));
        }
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
    fn keeps_centres_aligned_at_fractional_sizes_and_preserves_alpha() {
        let img = RgbaImage::from_fn(32, 24, |x, y| {
            if (6..26).contains(&x) && (6..18).contains(&y) {
                Rgba([0, 210, 55, 255])
            } else {
                Rgba([255, 0, 0, 0])
            }
        });
        for width in [48, 72, 87, 144, 224, 256] {
            let out = magnify(img.clone(), width, Style::Graphic, true);
            assert_eq!(out.dimensions(), (width, (width * 3 + 2) / 4));
            assert!(out.pixels().all(|p| p[0] == 0));
            for (x, y, p) in out.enumerate_pixels() {
                let mirror = out.get_pixel(out.width() - x - 1, out.height() - y - 1);
                assert!(p[3].abs_diff(mirror[3]) <= 1);
            }
        }
    }

    #[test]
    fn opaque_flat_background_stays_uniform_to_all_four_edges() {
        let src = RgbaImage::from_pixel(32, 32, grey(215));
        let out = magnify(src, 87, Style::Photo, false);
        assert!(out.pixels().all(|p| *p == grey(215)));
    }

    #[test]
    fn interpolation_does_not_overshoot_the_palette_of_a_diagonal() {
        let src = RgbaImage::from_fn(32, 32, |x, y| grey(if x > y { 210 } else { 40 }));
        let out = magnify(src, 72, Style::Graphic, false);
        assert!(
            out.pixels()
                .all(|p| p[0].abs_diff(p[1]) <= 1 && (30..=220).contains(&p[0]) && p[3] == 255)
        );
        assert!(out.pixels().any(|p| (75..=170).contains(&p[0])));
    }
}
