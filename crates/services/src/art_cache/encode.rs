//! Thumbnail passthrough (`hard_link` or atomic copy) and downscale encoding
//! for the on-disk art cache.

use std::path::Path;

use anyhow::{Context as _, Result};

use super::paths::write_atomic;

/// Maximum file size eligible for zero-decode thumbnail passthrough on small buckets.
const MAX_PASSTHROUGH_BYTES: u64 = 512 * 1024;
/// Maximum file size eligible for zero-decode passthrough on large hero buckets (`>= 1920`).
const MAX_PASSTHROUGH_LARGE_BYTES: u64 = 2 * 1024 * 1024;
/// JPEG quality for resized disk thumbnails (matches CDN visual fidelity at ~25% smaller size).
pub(crate) const THUMB_JPEG_QUALITY: u8 = 85;

/// Maximum thumbnail height allowed for a given physical width bucket.
pub fn max_thumb_height(width: u32) -> u32 {
    width.saturating_mul(2)
}

/// Fast path for thumbnails that already match the target format and width:
/// checks only the file size and image header (no pixel decode), then
/// atomically hard-links (or copies across filesystems) `source` to `out`.
pub fn try_passthrough(source: &Path, width: u32, keep_alpha: bool, out: &Path) -> Result<bool> {
    let Ok(meta) = std::fs::metadata(source) else {
        return Ok(false);
    };
    let limit = if width >= 1920 {
        MAX_PASSTHROUGH_LARGE_BYTES
    } else {
        MAX_PASSTHROUGH_BYTES
    };
    if meta.len() == 0 || meta.len() > limit {
        return Ok(false);
    }
    let Ok(reader) = image::ImageReader::open(source).and_then(|r| r.with_guessed_format()) else {
        return Ok(false);
    };
    let expected = if keep_alpha {
        image::ImageFormat::Png
    } else {
        image::ImageFormat::Jpeg
    };
    if reader.format() != Some(expected) {
        return Ok(false);
    }
    let Ok((src_w, src_h)) = reader.into_dimensions() else {
        return Ok(false);
    };
    if src_w == 0 || src_h == 0 || src_w > width || src_h > max_thumb_height(width) {
        return Ok(false);
    }
    write_atomic(out, |tmp| {
        if std::fs::hard_link(source, tmp).is_err() {
            std::fs::copy(source, tmp)?;
        }
        Ok(())
    })?;
    Ok(true)
}

/// Decode, downscale preserving aspect ratio, and atomically write a PNG or JPEG thumbnail.
pub fn resize(source: &Path, width: u32, keep_alpha: bool, out: &Path) -> Result<()> {
    let img = image::ImageReader::open(source)?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("decoding {}", source.display()))?;
    let max_height = max_thumb_height(width);
    let img = if img.width() > width || img.height() > max_height {
        img.resize(width, max_height, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    write_atomic(out, |tmp| {
        if keep_alpha {
            img.save_with_format(tmp, image::ImageFormat::Png)?;
        } else {
            let rgb = img.into_rgb8();
            let file = std::io::BufWriter::new(std::fs::File::create(tmp)?);
            image::codecs::jpeg::JpegEncoder::new_with_quality(file, THUMB_JPEG_QUALITY)
                .encode_image(&rgb)?;
        }
        Ok(())
    })
}
