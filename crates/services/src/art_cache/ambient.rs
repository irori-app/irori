//! Pre-blurred ambient backdrop generation, dominant color extraction, and
//! disk cache probing for [`super`].

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};

use super::encode::max_thumb_height;
use super::paths::{BUCKETS, ambient_paths, digest, write_atomic};
use super::pipeline::{DECODES, original};

/// Width of blurred backdrops in physical pixels.
pub const AMBIENT_WIDTH: u32 = 480;
/// Width of sharp (unblurred) backdrops in physical pixels.
pub const AMBIENT_SHARP_WIDTH: u32 = 1280;
/// Blur radius (Gaussian sigma) of backdrops at [`AMBIENT_WIDTH`] (`1.1` at
/// 480 px matches `2.2` at 960 px).
pub const AMBIENT_BLUR: f32 = 1.1;
/// Softer blur radius (Gaussian sigma) at [`AMBIENT_WIDTH`] (`4.0` at 480 px
/// matches `8.0` at 960 px) for dense form views such as Game Settings.
pub const AMBIENT_BLUR_SOFT: f32 = 4.0;

/// Blur strength for pre-blurred ambient backdrops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AmbientBlur {
    /// Standard soft-focus (`1.1` sigma at 480 px) used by Game Page, Focus, and Library.
    #[default]
    Standard,
    /// Softer blur (`4.0` sigma at 480 px) behind dense form views such as Game Settings.
    Soft,
    /// Unblurred full-detail backdrop (`0.0` sigma at 1280 px) for crisp library art.
    Sharp,
}

impl AmbientBlur {
    /// Gaussian sigma used for [`image::imageops::fast_blur`].
    pub fn sigma(self) -> f32 {
        match self {
            AmbientBlur::Standard => AMBIENT_BLUR,
            AmbientBlur::Soft => AMBIENT_BLUR_SOFT,
            AmbientBlur::Sharp => 0.0,
        }
    }

    /// Cache filename suffix distinguishing blur presets on disk.
    pub fn cache_suffix(self) -> &'static str {
        match self {
            AmbientBlur::Standard => "ambient8",
            AmbientBlur::Soft => "ambient10-soft",
            AmbientBlur::Sharp => "ambient11-sharp",
        }
    }

    pub(crate) fn width(self) -> u32 {
        match self {
            AmbientBlur::Sharp => AMBIENT_SHARP_WIDTH,
            AmbientBlur::Standard | AmbientBlur::Soft => AMBIENT_WIDTH,
        }
    }

    pub(crate) fn jpeg_quality(self) -> u8 {
        match self {
            AmbientBlur::Standard => 75,
            AmbientBlur::Soft => 72,
            AmbientBlur::Sharp => super::encode::THUMB_JPEG_QUALITY,
        }
    }
}

/// The blurred backdrop and dominant colour of one image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ambient {
    pub backdrop: Arc<Path>,
    /// sRGB colour the art is mostly made of: its most common vivid hue, or
    /// its average for art without one.
    pub rgb: [u8; 3],
    /// The darkest and the lightest pixel of the blurred copy (sRGB), the
    /// extremes anything drawn over the backdrop can meet.
    pub darkest: [u8; 3],
    pub lightest: [u8; 3],
}

/// The pixels of least and greatest luminance.
pub fn tonal_range(img: &image::RgbImage) -> ([u8; 3], [u8; 3]) {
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

/// Decode `source`, generate the blurred backdrop JPEG at `image`, and persist
/// the dominant + tonal range palette to `rgb_path`.
pub fn write_ambient(
    source: &Path,
    blur: AmbientBlur,
    image: &Path,
    rgb_path: &Path,
) -> Result<Ambient> {
    let img = image::ImageReader::open(source)?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("decoding {}", source.display()))?;
    // `thumbnail` downscales in a single pass directly into the target buffer
    // without allocating an intermediate `src_width * dst_height` image; clamp
    // to the source width so smaller artwork is never upscaled.
    let target_w = blur.width().min(img.width().max(1));
    let max_h = max_thumb_height(target_w);
    let (rgb, output) = {
        let small = if img.width() <= target_w && img.height() <= max_h {
            img.into_rgb8()
        } else {
            img.thumbnail(target_w, max_h).into_rgb8()
        };
        let rgb = dominant_color(&image::imageops::thumbnail(&small, 64, 64));
        let output = if blur.sigma() > 0.0 {
            image::imageops::fast_blur(&small, blur.sigma())
        } else {
            small
        };
        (rgb, output)
    };
    let (darkest, lightest) = tonal_range(&output);
    write_atomic(image, |tmp| {
        let file = std::io::BufWriter::new(std::fs::File::create(tmp)?);
        image::codecs::jpeg::JpegEncoder::new_with_quality(file, blur.jpeg_quality())
            .encode_image(&output)?;
        Ok(())
    })?;
    let palette = hex::encode([
        rgb[0],
        rgb[1],
        rgb[2],
        darkest[0],
        darkest[1],
        darkest[2],
        lightest[0],
        lightest[1],
        lightest[2],
    ]);
    write_atomic(rgb_path, |tmp| Ok(std::fs::write(tmp, &palette)?))?;
    Ok(Ambient {
        backdrop: image.into(),
        rgb,
        darkest,
        lightest,
    })
}

/// Find the smallest already-cached RGB8 JPEG thumbnail at least `min_width`
/// wide in `thumbs_dir` so blurred ambient generation (`Standard`/`Soft`,
/// 480 px) avoids decoding a multi-megapixel original.
fn cached_ambient_thumb(thumbs_dir: &Path, key_digest: &str, min_width: u32) -> Option<PathBuf> {
    BUCKETS
        .iter()
        .copied()
        .filter(|&b| b >= min_width)
        .map(|b| thumbs_dir.join(format!("{key_digest}-{b}.jpg")))
        .find(|p| p.is_file())
}

/// Reads what [`write_ambient`] wrote. Files from before the tonal range was
/// recorded hold only the colour; they read as missing, so they are made again.
pub fn read_ambient(image: &Path, rgb: &Path) -> Option<Ambient> {
    if !image.is_file() {
        return None;
    }
    let bytes = hex::decode(std::fs::read_to_string(rgb).ok()?.trim()).ok()?;
    let [r, g, b, dr, dg, db, lr, lg, lb]: [u8; 9] = bytes.try_into().ok()?;
    Some(Ambient {
        backdrop: image.into(),
        rgb: [r, g, b],
        darkest: [dr, dg, db],
        lightest: [lr, lg, lb],
    })
}

/// Probe the disk ambient cache in `spawn_blocking` first; on a miss, reuse an
/// existing RGB8 thumbnail (`>= blur.width()`) for blurred presets or fetch
/// the original (gated by `acquire_download`) and produce the backdrop off the
/// UI thread.
pub async fn resolve_ambient<F, Fut, G>(
    url: &str,
    blur: AmbientBlur,
    acquire_download: F,
) -> Result<Ambient>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<G>>,
{
    let (image, rgb): (PathBuf, PathBuf) = ambient_paths(url, blur);
    let probe_img = image.clone();
    let probe_rgb = rgb.clone();
    let key_digest = digest(url);
    let can_reuse_thumb = blur.sigma() > 0.0;
    let min_w = blur.width();
    let (found, thumb_source) = irori_core::task::spawn_blocking(move || {
        if let Some(amb) = read_ambient(&probe_img, &probe_rgb) {
            return (Some(amb), None);
        }
        let thumb = can_reuse_thumb
            .then(|| probe_img.parent())
            .flatten()
            .and_then(|dir| cached_ambient_thumb(dir, &key_digest, min_w));
        (None, thumb)
    })
    .await?;
    if let Some(amb) = found {
        return Ok(amb);
    }
    if let Some(thumb) = thumb_source {
        let _decode = DECODES.clone().acquire_owned().await?;
        let img_out = image.clone();
        let rgb_out = rgb.clone();
        let res = irori_core::task::spawn_blocking(move || {
            write_ambient(&thumb, blur, &img_out, &rgb_out)
        })
        .await?;
        if let Ok(amb) = res {
            return Ok(amb);
        }
    }
    let source = original(url, acquire_download).await?;
    let _decode = DECODES.clone().acquire_owned().await?;
    irori_core::task::spawn_blocking(move || write_ambient(&source, blur, &image, &rgb)).await?
}
