//! Streaming reductions for common desktop and Big Screen artwork. Keep the
//! existing filters, pixel centres, colour tags and rounding of the disk cache.
use image::{DynamicImage, GenericImageView as _, RgbImage, RgbaImage, imageops::FilterType};

/// Only called for reductions. Clamp thin panoramas to at least one pixel.
fn fit((w, h): (u32, u32), max_w: u32, max_h: u32) -> (u32, u32) {
    let scale = (f64::from(max_w) / f64::from(w)).min(f64::from(max_h) / f64::from(h));
    let side = |n| ((f64::from(n) * scale).round() as u32).max(1);
    (side(w), side(h))
}

// Store all horizontal kernels contiguously. The vertical kernel is used
// once, so reuse a single small allocation for successive destination rows.
fn weights(size: usize, step: f32, dst: usize, buffer: &mut Vec<f32>) -> usize {
    let centre = (dst as f32 + 0.5) * step;
    let start = ((centre - step).floor() as usize).min(size - 1);
    let end = ((centre + step).ceil() as usize).min(size);
    let offset = buffer.len();
    let mut sum = 0.;
    for i in start..end {
        let distance = ((i as f32 - (centre - 0.5)) / step).abs();
        let weight = (1.0 - distance).max(0.);
        sum += weight;
        buffer.push(weight);
    }
    for weight in buffer.iter_mut().skip(offset) {
        *weight /= sum;
    }
    start
}

// Triangle samples are nonnegative. Widen before adding half a unit
// so e.g. the f32 immediately below 0.5 still truncates to zero. This
// avoids a call to roundf per colour channel on baseline x86-64.
fn rounded_channel(value: f32) -> u8 {
    (f64::from(value) + 0.5) as u8
}

fn triangle<const C: usize>(src: &[u8], width: usize, out: &mut [u8], target: usize) -> Option<()> {
    let stride = width * C;
    let height = src.len() / stride;
    let rows = out.len() / (target * C);
    let x_step = width as f32 / target as f32;
    let y_step = height as f32 / rows as f32;
    let mut x_weights = Vec::with_capacity(width * 2 + target);
    let columns: Vec<_> = (0..target)
        .map(|x| {
            let offset = x_weights.len();
            let first = weights(width, x_step, x, &mut x_weights);
            (first * C, offset..x_weights.len())
        })
        .collect();
    let mut line = vec![0f32; stride];
    let mut y_weights = Vec::new();
    for (y, row) in out.chunks_exact_mut(target * C).enumerate() {
        line.fill(0.);
        y_weights.clear();
        let first = weights(height, y_step, y, &mut y_weights);
        // Contiguous channel loads let the compiler vectorise this pass.
        for (&w, pixels) in y_weights
            .iter()
            .zip(src.get(first * stride..)?.chunks_exact(stride))
        {
            if w != 0. {
                for (dst, &v) in line.iter_mut().zip(pixels) {
                    *dst += w * f32::from(v);
                }
            }
        }
        for ((start, range), dst) in columns.iter().zip(row.chunks_exact_mut(C)) {
            let taps = x_weights.get(range.clone())?;
            let mut value = [0f32; C];
            for (sample, &weight) in line.get(*start..)?.chunks_exact(C).zip(taps) {
                for (channel, v) in value.iter_mut().zip(sample) {
                    *channel += weight * v;
                }
            }
            for (channel, v) in dst.iter_mut().zip(value) {
                *channel = rounded_channel(v);
            }
        }
    }
    Some(())
}

// Bound the temporary scanline even for degenerate panoramas. Bit depths,
// colour models and sizes outside this fast path use the reference filters.
fn supported(img: &DynamicImage) -> bool {
    (1..=65536).contains(&img.width()) && (1..=65536).contains(&img.height())
}

fn streamed(img: &DynamicImage, w: u32, h: u32) -> Option<DynamicImage> {
    let width = img.width() as usize;
    let mut dst = match img {
        DynamicImage::ImageRgb8(src) => {
            let mut dst = RgbImage::new(w, h);
            triangle::<3>(src, width, &mut dst, w as usize)?;
            DynamicImage::ImageRgb8(dst)
        }
        DynamicImage::ImageRgba8(src) => {
            let mut dst = RgbaImage::new(w, h);
            triangle::<4>(src, width, &mut dst, w as usize)?;
            DynamicImage::ImageRgba8(dst)
        }
        _ => return None,
    };
    dst.set_color_space(img.color_space()).ok()?;
    Some(dst)
}

/// Fit a thumbnail inside the requested bounds with triangle filtering.
pub fn cover(img: &DynamicImage, width: u32, height: u32) -> DynamicImage {
    if supported(img) && (width < img.width() || height < img.height()) {
        let (w, h) = fit(img.dimensions(), width, height);
        if let Some(dst) = streamed(img, w, h) {
            return dst;
        }
    }
    img.resize(width, height, FilterType::Triangle)
}

// Backdrops use integer box averages, not the triangle filter. Sum adjacent
// rows in source order once and discard alpha just as into_rgb8 would.
fn blocks(input: usize, output: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
    let step = input as f32 / output as f32;
    (0..output).map(move |i| {
        let left = i as f32 * step;
        let start = (left.ceil() as usize).min(input - 1);
        let end = ((left + step).ceil() as usize).min(input);
        start..end
    })
}

fn box_rgb<const C: usize>(src: &[u8], width: usize, w: u32, h: u32) -> Option<RgbImage> {
    let stride = width * C;
    let height = src.len() / stride;
    let cols: Vec<_> = blocks(width, w as usize).collect();
    let mut dst = RgbImage::new(w, h);
    let mut line = vec![0u32; stride];
    for (ys, row) in blocks(height, h as usize).zip(dst.rows_mut()) {
        line.fill(0);
        for pixels in src
            .get(ys.start * stride..ys.end * stride)?
            .chunks_exact(stride)
        {
            for (sum, &v) in line.iter_mut().zip(pixels) {
                *sum += u32::from(v);
            }
        }
        for (xs, p) in cols.iter().zip(row) {
            let n = u32::try_from(xs.len() * ys.len()).ok()?;
            if n == 0 || n > u32::MAX / 256 {
                return None;
            }
            let mut sum = [n / 2; 3];
            for px in line.get(xs.start * C..xs.end * C)?.chunks_exact(C) {
                for (v, &component) in sum.iter_mut().zip(px) {
                    *v += component;
                }
            }
            p.0 = sum.map(|v| (v / n) as u8);
        }
    }
    Some(dst)
}

/// Fit an ambient background and convert its box averages to RGB.
pub fn backdrop(img: &DynamicImage, width: u32, height: u32) -> RgbImage {
    let (w, h) = fit(img.dimensions(), width, height);
    let sw = img.width() as usize;
    if !supported(img) || (width >= img.width() && height >= img.height()) {
        return img.thumbnail(width, height).into_rgb8();
    }
    let rgb = match img {
        DynamicImage::ImageRgb8(src) => box_rgb::<3>(src, sw, w, h),
        DynamicImage::ImageRgba8(src) => box_rgb::<4>(src, sw, w, h),
        _ => None,
    };
    rgb.and_then(|mut out| {
        out.set_color_space(img.color_space()).ok()?;
        Some(out)
    })
    .unwrap_or_else(|| img.thumbnail(width, height).into_rgb8())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn channel_rounding_matches_reference_around_every_half_step() {
        for i in 0..=255u8 {
            let mid = f32::from(i) + 0.5;
            for v in [mid.next_down(), mid, mid.next_up()] {
                assert_eq!(rounded_channel(v), v.round() as u8);
            }
        }
    }

    #[test]
    fn streamed_filters_match_reference_pixels_and_rounding() {
        for (w, h, width, height) in [
            (1, 61, 19, 29),
            (95, 1, 11, 7),
            (57, 63, 1, 1),
            (57, 63, 17, 31),
            (151, 239, 73, 146),
            (641, 361, 480, 960),
            (600, 900, 240, 480),
            (1366, 768, 1280, 2560),
            (823, 410, 721, 1442),
        ] {
            let pixels = RgbaImage::from_fn(w, h, |x, y| {
                image::Rgba([
                    (x * 97 + y * 43) as u8,
                    ((y * 17) ^ (x * 59)) as u8,
                    (x + y * 231) as u8,
                    (x * 39 + y) as u8,
                ])
            });
            for src in [
                DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(pixels.clone()).into_rgb8()),
                DynamicImage::ImageRgba8(pixels),
            ] {
                let target = src.resize(width, height, FilterType::Triangle);
                let actual = cover(&src, width, height);
                assert_eq!(actual.dimensions(), target.dimensions());
                assert_eq!(actual.color(), target.color());
                assert!(
                    actual.as_bytes() == target.as_bytes(),
                    "cover {w}x{h} at {width}"
                );
                let target = src.thumbnail(width, height).into_rgb8();
                let actual = backdrop(&src, width, height);
                assert!(actual == target, "backdrop {w}x{h} at {width}");
            }
        }
    }

    #[test]
    fn preserves_unusual_colour_models_on_the_reference_path() {
        let src = DynamicImage::ImageLuma16(image::ImageBuffer::from_fn(41, 97, |x, y| {
            image::Luma([(x * y * 15) as u16])
        }));
        assert_eq!(
            cover(&src, 25, 50),
            src.resize(25, 50, FilterType::Triangle)
        );
        assert_eq!(backdrop(&src, 25, 50), src.thumbnail(25, 50).into_rgb8());
    }
}
