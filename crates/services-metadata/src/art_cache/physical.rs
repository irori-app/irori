//! Transparent physical-media cutout validation, margin trimming, and atomic
//! PNG writing for emulated cartridge and disc art shown behind game logos.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use image::{DynamicImage, GenericImageView as _, ImageFormat, ImageReader, RgbaImage};

use super::encode::max_thumb_height;
use super::paths::write_atomic;

/// Maximum pixel dimension allowed for a physical-media cutout before decoding.
const MAX_PHYSICAL_DIM: u32 = 8192;
/// Maximum total pixels allowed before decoding (32 MP).
const MAX_PHYSICAL_PIXELS: u64 = 32_000_000;
/// Maximum bytes accepted for a physical-media file or URL.
const MAX_PHYSICAL_BYTES: usize = 20 * 1024 * 1024;
/// Edge pixels with alpha below this count as transparent cutout background.
const CLEAR_EDGE_ALPHA: u8 = 250;

/// Validate that `bytes` is a transparent PNG or WebP cutout (rejecting opaque
/// scans, blank images, non-PNG/WebP formats, and oversized inputs), trim empty
/// transparent margins at source resolution, and scale to fit `(max_w, max_h)`.
pub fn validate_and_trim_cutout(bytes: &[u8], max_w: u32, max_h: u32) -> Result<DynamicImage> {
    if bytes.is_empty() || bytes.len() > MAX_PHYSICAL_BYTES {
        bail!("physical media image size is out of bounds");
    }
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .context("could not sniff physical media image format")?;
    let Some(format) = reader.format() else {
        bail!("unknown physical media image format");
    };
    if !matches!(format, ImageFormat::Png | ImageFormat::WebP) {
        bail!("physical media requires PNG or WebP");
    }
    let (w, h) = reader
        .into_dimensions()
        .context("could not read physical media image dimensions")?;
    if w == 0
        || h == 0
        || w > MAX_PHYSICAL_DIM
        || h > MAX_PHYSICAL_DIM
        || u64::from(w).saturating_mul(u64::from(h)) > MAX_PHYSICAL_PIXELS
    {
        bail!("physical media image dimensions are out of bounds");
    }
    let decoded = image::load_from_memory_with_format(bytes, format)
        .context("could not decode physical media image")?;
    if !decoded.color().has_alpha() {
        bail!("physical media image has no alpha channel");
    }
    let rgba = decoded.into_rgba8();
    if !has_clear_edge(&rgba) {
        bail!("physical media image has an opaque background");
    }
    let (min_x, min_y, crop_w, crop_h) = visible_bounds(&rgba)
        .ok_or_else(|| anyhow::anyhow!("physical media image has no visible pixels"))?;
    let trimmed = if min_x == 0 && min_y == 0 && crop_w == w && crop_h == h {
        rgba
    } else {
        image::imageops::crop_imm(&rgba, min_x, min_y, crop_w, crop_h).to_image()
    };
    let img = DynamicImage::ImageRgba8(trimmed);
    let (tw, th) = img.dimensions();
    if tw > max_w || th > max_h {
        Ok(img.resize(max_w, max_h, image::imageops::FilterType::CatmullRom))
    } else {
        Ok(img)
    }
}

/// Read `source`, validate and trim it as a transparent cutout fitting `width`,
/// and write the result atomically as PNG to `out`. Blocking.
pub(crate) fn write_physical_cutout(source: &Path, width: u32, out: &Path) -> Result<()> {
    let meta = std::fs::metadata(source)
        .with_context(|| format!("reading metadata for {}", source.display()))?;
    if meta.len() == 0 || meta.len() > MAX_PHYSICAL_BYTES as u64 {
        bail!("physical media file size is out of bounds");
    }
    let bytes = std::fs::read(source)
        .with_context(|| format!("reading physical media source {}", source.display()))?;
    let cutout = validate_and_trim_cutout(&bytes, width, max_thumb_height(width))?;
    write_atomic(out, |tmp| {
        Ok(cutout.save_with_format(tmp, ImageFormat::Png)?)
    })
}

/// Validate a manual local `.png`/`.webp` path or `https://` URL off the UI
/// thread before persisting `GameOverrides::art_media`.
pub async fn validate_manual_physical_source(source: &str) -> Result<()> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        bail!("empty physical media source");
    }
    if trimmed.starts_with("https://") {
        let mut resp = irori_core_io::http::client()
            .get(trimmed)
            .send()
            .await
            .map_err(|e| e.without_url())
            .context("could not download image")?
            .error_for_status()
            .map_err(|e| e.without_url())
            .context("image server returned an error")?;
        if resp
            .content_length()
            .is_some_and(|n| n > MAX_PHYSICAL_BYTES as u64)
        {
            bail!("image is too large");
        }
        let mut buf = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| e.without_url())
            .context("image download interrupted")?
        {
            if buf.len().saturating_add(chunk.len()) > MAX_PHYSICAL_BYTES {
                bail!("image is too large");
            }
            buf.extend_from_slice(&chunk);
        }
        return irori_core::task::spawn_blocking(move || {
            validate_and_trim_cutout(&buf, 1024, 1024).map(|_| ())
        })
        .await?;
    }
    if trimmed.contains("://") && !trimmed.starts_with("file://") {
        bail!("only https:// URLs or local PNG/WebP files are supported");
    }
    let path = if let Some(p) = trimmed.strip_prefix("file://") {
        PathBuf::from(p)
    } else {
        let p = Path::new(trimmed);
        if !p.is_absolute() {
            bail!("invalid local file path");
        }
        p.to_path_buf()
    };
    irori_core::task::spawn_blocking(move || {
        let meta = std::fs::metadata(&path).context("could not read file")?;
        if meta.len() == 0 || meta.len() > MAX_PHYSICAL_BYTES as u64 {
            bail!("image is too large");
        }
        let bytes = std::fs::read(&path).context("could not read file")?;
        validate_and_trim_cutout(&bytes, 1024, 1024).map(|_| ())
    })
    .await?
}

/// True when at least one pixel on the outer perimeter is transparent or
/// translucent, indicating a cutout rather than an opaque rectangular scan.
fn has_clear_edge(img: &RgbaImage) -> bool {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return false;
    }
    for x in 0..w {
        if img.get_pixel(x, 0).0[3] < CLEAR_EDGE_ALPHA
            || img.get_pixel(x, h - 1).0[3] < CLEAR_EDGE_ALPHA
        {
            return true;
        }
    }
    for y in 1..h.saturating_sub(1) {
        if img.get_pixel(0, y).0[3] < CLEAR_EDGE_ALPHA
            || img.get_pixel(w - 1, y).0[3] < CLEAR_EDGE_ALPHA
        {
            return true;
        }
    }
    false
}

/// Tight `(min_x, min_y, width, height)` bounding box of pixels with `alpha > 0`.
fn visible_bounds(img: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for (x, y, px) in img.enumerate_pixels() {
        if px.0[3] > 0 {
            found = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    found.then(|| (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
}

#[cfg(test)]
#[path = "physical_tests.rs"]
mod tests;
