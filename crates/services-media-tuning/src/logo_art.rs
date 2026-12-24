//! Alpha-trimmed game logo caching and resolution off the UI thread.

use std::future::Future;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use image::{DynamicImage, GenericImageView as _, ImageFormat, ImageReader, RgbaImage};
use irori_core::Paths;
use irori_services::art_cache::paths::{aspect_of, digest};
use irori_services::art_cache::pipeline;

const MAX_LOGO_BYTES: usize = 32 * 1024 * 1024;
const MAX_LOGO_DIM: u32 = 8192;
const MAX_LOGO_PIXELS: u64 = 32 * 1024 * 1024;

/// Disk cache path for an alpha-trimmed logo at `width`.
pub fn logo_thumb_path(url: &str, width: u32) -> PathBuf {
    Paths::get()
        .images_dir()
        .join("thumbs")
        .join(format!("{}-logo-{width}.png", digest(url)))
}

/// Persisted aspect-index key for a trimmed logo URL.
pub fn logo_aspect_key(url: &str) -> String {
    format!("logo:{}", digest(url))
}

/// Remove cached trimmed logo files for `urls` across all thumbnail buckets.
pub fn forget_logo_files(urls: &[String]) {
    for url in urls {
        for width in irori_services::art_cache::paths::BUCKETS {
            let path = logo_thumb_path(url, width);
            if path.is_file()
                && let Err(err) = std::fs::remove_file(&path)
            {
                tracing::debug!(?err, path = %path.display(), "could not remove cached logo");
            }
        }
    }
}

/// Tight `(min_x, min_y, width, height)` bounding box of pixels with `alpha > min_alpha`.
fn visible_bounds_alpha(img: &RgbaImage, min_alpha: u8) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = img.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for (x, y, px) in img.enumerate_pixels() {
        if px.0[3] > min_alpha {
            found = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    found.then(|| (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
}

/// Read `source`, trim empty transparent margins (keeping a 2px margin so
/// antialiased edges stay intact), scale to fit `width`, write atomically as
/// PNG to `out`, and return the final `(width, height)` dimensions. Blocking.
pub fn write_trimmed_logo(source: &Path, width: u32, out: &Path) -> Result<(u32, u32)> {
    let meta = std::fs::metadata(source)
        .with_context(|| format!("reading metadata for {}", source.display()))?;
    if meta.len() == 0 || meta.len() > MAX_LOGO_BYTES as u64 {
        bail!("logo image file size is out of bounds");
    }
    let bytes = std::fs::read(source)
        .with_context(|| format!("reading logo source {}", source.display()))?;
    let reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .context("could not sniff logo image format")?;
    let (w, h) = reader
        .into_dimensions()
        .context("could not read logo dimensions")?;
    if w == 0
        || h == 0
        || w > MAX_LOGO_DIM
        || h > MAX_LOGO_DIM
        || u64::from(w).saturating_mul(u64::from(h)) > MAX_LOGO_PIXELS
    {
        bail!("logo image dimensions are out of bounds");
    }
    let decoded = image::load_from_memory(&bytes).context("could not decode logo image")?;
    let trimmed = if decoded.color().has_alpha() {
        let rgba = decoded.to_rgba8();
        if let Some((min_x, min_y, crop_w, crop_h)) = visible_bounds_alpha(&rgba, 4) {
            let pad = 2u32;
            let x0 = min_x.saturating_sub(pad);
            let y0 = min_y.saturating_sub(pad);
            let x1 = (min_x + crop_w + pad).min(rgba.width());
            let y1 = (min_y + crop_h + pad).min(rgba.height());
            DynamicImage::ImageRgba8(
                image::imageops::crop_imm(&rgba, x0, y0, x1 - x0, y1 - y0).to_image(),
            )
        } else {
            DynamicImage::ImageRgba8(rgba)
        }
    } else {
        decoded
    };
    let max_h = width.saturating_mul(2);
    let (tw, th) = trimmed.dimensions();
    let final_img = if tw > width || th > max_h {
        trimmed.resize(width, max_h, image::imageops::FilterType::CatmullRom)
    } else {
        trimmed
    };
    let dims = final_img.dimensions();
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = out.with_extension("tmp");
    final_img.save_with_format(&tmp, ImageFormat::Png)?;
    std::fs::rename(&tmp, out)?;
    Ok(dims)
}

/// Resolve an alpha-trimmed logo at `width` off the UI thread.
///
/// Probes the disk cache first; when `allow_fetch` is `false` and the trimmed
/// PNG is not cached yet, returns `Ok(None)` without starting a download.
pub async fn resolve_logo<F, Fut, G>(
    url: &str,
    width: u32,
    allow_fetch: bool,
    acquire_download: F,
) -> Result<Option<(PathBuf, Option<f32>)>>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<G>>,
{
    let out = logo_thumb_path(url, width);
    let probe = out.clone();
    if let Some(dims) = irori_core::task::spawn_blocking(move || {
        probe
            .is_file()
            .then(|| image::image_dimensions(&probe).ok())
    })
    .await?
    {
        return Ok(Some((out, dims.and_then(|(w, h)| aspect_of(w, h)))));
    }
    if !allow_fetch {
        return Ok(None);
    }
    let thumb = pipeline::resolve_thumb(url, width, true, acquire_download).await?;
    let source = thumb.path;
    let dest = out.clone();
    let (w, h) =
        irori_core::task::spawn_blocking(move || write_trimmed_logo(&source, width, &dest))
            .await??;
    Ok(Some((out, aspect_of(w, h))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn write_trimmed_logo_crops_transparent_padding_and_keeps_margin() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("padded-logo.png");
        let out = tmp.path().join("trimmed-logo.png");
        let mut canvas = RgbaImage::from_pixel(400, 200, Rgba([0, 0, 0, 0]));
        // Low-alpha dust that should be ignored (<= 4).
        canvas.put_pixel(10, 10, Rgba([255, 255, 255, 3]));
        for y in 80..120 {
            for x in 150..250 {
                canvas.put_pixel(x, y, Rgba([240, 200, 90, 255]));
            }
        }
        let mut png = Vec::new();
        DynamicImage::ImageRgba8(canvas)
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        std::fs::write(&src, png).unwrap();
        let dims = write_trimmed_logo(&src, 512, &out).unwrap();
        assert_eq!(dims, (104, 44));
        assert!(out.is_file());
    }
}
