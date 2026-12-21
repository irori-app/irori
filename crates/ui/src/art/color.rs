//! Pure pixel-analysis helpers for ambient backdrops: dominant hue extraction
//! and luminance tonal range measurement.

/// The pixels of least and greatest luminance.
pub(super) fn tonal_range(img: &image::RgbImage) -> ([u8; 3], [u8; 3]) {
    let luma = |p: &[u8; 3]| 2126 * p[0] as u32 + 7152 * p[1] as u32 + 722 * p[2] as u32;
    let mut pixels = img.pixels().map(|p| p.0);
    let Some(first) = pixels.next() else {
        return ([0; 3], [255; 3]);
    };
    pixels.fold((first, first), |(dark, light), p| {
        (
            if luma(&p) < luma(&dark) { p } else { dark },
            if luma(&p) > luma(&light) { p } else { light },
        )
    })
}

/// The colour an image is mostly made of. Pixels vote for one of 24 hue
/// bins, weighted by how vivid they are (near-grey, near-black and
/// near-white pixels barely count); the winning bin's average is the answer.
/// Images with no vivid colour at all get their plain average.
pub fn dominant_color(img: &image::RgbImage) -> [u8; 3] {
    const BINS: usize = 24;
    let mut bins = [[0f64; 4]; BINS];
    let mut total = [0f64; 3];
    for p in img.pixels() {
        let [r, g, b] = p.0.map(|c| c as f64 / 255.0);
        total[0] += r;
        total[1] += g;
        total[2] += b;
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let chroma = max - min;
        if chroma < 0.08 || max < 0.15 {
            continue;
        }
        let hue = if max == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if max == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        } / 6.0;
        // Vivid, mid-bright pixels weigh most; pale highlights least.
        let weight = chroma * (1.0 - (max - 0.6).abs());
        let bin = &mut bins[((hue * BINS as f64) as usize).min(BINS - 1)];
        bin[0] += r * weight;
        bin[1] += g * weight;
        bin[2] += b * weight;
        bin[3] += weight;
    }
    let to_u8 = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let best = bins.iter().max_by(|a, b| a[3].total_cmp(&b[3]));
    match best {
        Some(bin) if bin[3] > img.pixels().len() as f64 * 0.01 => {
            [bin[0], bin[1], bin[2]].map(|c| to_u8(c / bin[3]))
        }
        _ => {
            let n = img.pixels().len().max(1) as f64;
            total.map(|c| to_u8(c / n))
        }
    }
}
