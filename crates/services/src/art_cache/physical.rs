//! Transparent physical-media cutout validation, margin trimming, and atomic
//! PNG writing for emulated cartridge and disc art shown behind game logos.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use image::{DynamicImage, GenericImageView as _, ImageFormat, ImageReader, RgbaImage};

use super::encode::max_thumb_height;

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
    let rgba = decoded.to_rgba8();
    if !has_clear_edge(&rgba) {
        bail!("physical media image has an opaque background");
    }
    let (min_x, min_y, crop_w, crop_h) = visible_bounds(&rgba)
        .ok_or_else(|| anyhow::anyhow!("physical media image has no visible pixels"))?;
    let trimmed = image::imageops::crop_imm(&rgba, min_x, min_y, crop_w, crop_h).to_image();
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
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = out.with_extension("tmp");
    cutout.save_with_format(&tmp, ImageFormat::Png)?;
    std::fs::rename(&tmp, out)?;
    Ok(())
}

/// Validate a manual local `.png`/`.webp` path or `https://` URL off the UI
/// thread before persisting `GameOverrides::art_media`.
pub async fn validate_manual_physical_source(source: &str) -> Result<()> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        bail!("empty physical media source");
    }
    if trimmed.starts_with("https://") {
        let mut resp = irori_core::http::client()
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
mod tests {
    use super::*;
    use image::{ImageEncoder as _, Rgba};

    fn encode_png(rgba: &RgbaImage) -> Vec<u8> {
        let mut buf = Vec::new();
        image::codecs::png::PngEncoder::new(&mut buf)
            .write_image(
                rgba.as_raw(),
                rgba.width(),
                rgba.height(),
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        buf
    }

    fn encode_jpeg(rgb: &image::RgbImage) -> Vec<u8> {
        let mut buf = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 85)
            .encode_image(rgb)
            .unwrap();
        buf
    }

    #[test]
    fn rejects_opaque_png_blank_png_and_jpeg() {
        let opaque = RgbaImage::from_pixel(32, 32, Rgba([255, 255, 255, 255]));
        let err = validate_and_trim_cutout(&encode_png(&opaque), 128, 128).unwrap_err();
        assert!(format!("{err:#}").contains("opaque"), "{err:#}");

        let blank = RgbaImage::from_pixel(32, 32, Rgba([0, 0, 0, 0]));
        let err = validate_and_trim_cutout(&encode_png(&blank), 128, 128).unwrap_err();
        assert!(format!("{err:#}").contains("no visible"), "{err:#}");

        let jpg = image::RgbImage::from_pixel(32, 32, image::Rgb([100, 120, 140]));
        let err = validate_and_trim_cutout(&encode_jpeg(&jpg), 128, 128).unwrap_err();
        assert!(format!("{err:#}").contains("PNG or WebP"), "{err:#}");
    }

    #[test]
    fn trims_transparent_margins_and_preserves_aspect_when_resizing() {
        let mut canvas = RgbaImage::from_pixel(200, 200, Rgba([0, 0, 0, 0]));
        for y in 75..125 {
            for x in 50..150 {
                canvas.put_pixel(x, y, Rgba([210, 40, 40, 255]));
            }
        }
        let png = encode_png(&canvas);
        let trimmed = validate_and_trim_cutout(&png, 256, 256).unwrap();
        assert_eq!(trimmed.dimensions(), (100, 50));

        let scaled = validate_and_trim_cutout(&png, 50, 50).unwrap();
        assert_eq!(scaled.dimensions(), (50, 25));
    }

    #[tokio::test]
    async fn manual_validator_checks_local_files_and_rejects_http_urls() {
        let tmp = tempfile::tempdir().unwrap();
        let good = tmp.path().join("cart.png");
        let mut canvas = RgbaImage::from_pixel(40, 40, Rgba([0, 0, 0, 0]));
        for y in 8..32 {
            for x in 8..32 {
                canvas.put_pixel(x, y, Rgba([80, 160, 240, 255]));
            }
        }
        std::fs::write(&good, encode_png(&canvas)).unwrap();
        validate_manual_physical_source(good.to_str().unwrap())
            .await
            .unwrap();

        let bad = tmp.path().join("opaque.png");
        let opaque = RgbaImage::from_pixel(40, 40, Rgba([200, 200, 200, 255]));
        std::fs::write(&bad, encode_png(&opaque)).unwrap();
        assert!(
            validate_manual_physical_source(bad.to_str().unwrap())
                .await
                .is_err()
        );

        assert!(
            validate_manual_physical_source("http://example.org/cart.png")
                .await
                .is_err()
        );
    }
}
