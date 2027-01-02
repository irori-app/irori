//! Desktop notification art resolution and square-fitted PNG generation.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result};

use super::paths::{bucket, digest, fitted_path, thumb_path, write_atomic};
use super::pipeline::resolve_thumb;

/// How long a desktop notification waits for its picture before it shows
/// without one.
pub const NOTIFICATION_ART_WAIT: Duration = Duration::from_secs(4);

/// A copy of the thumbnail at `thumb` fitted in a `size`-pixel square, as a
/// PNG beside it (`<thumb>-notify<size>.png`, cleaned up with its art).
pub(crate) fn fit_for_notification(thumb: &Path, size: u32) -> Result<PathBuf> {
    let out = fitted_path(thumb, size).context("thumbnail has no file name")?;
    if out.is_file() {
        return Ok(out);
    }
    let img = image::ImageReader::open(thumb)?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("decoding {}", thumb.display()))?;
    let art = if img.width() > size || img.height() > size {
        img.resize(size, size, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let rgba = art.into_rgba8();
    let square = if rgba.dimensions() == (size, size) {
        rgba
    } else {
        let mut square = image::RgbaImage::new(size, size);
        image::imageops::replace(
            &mut square,
            &rgba,
            i64::from(size.saturating_sub(rgba.width()) / 2),
            i64::from(size.saturating_sub(rgba.height()) / 2),
        );
        square
    };
    write_atomic(&out, |tmp| {
        Ok(square.save_with_format(tmp, image::ImageFormat::Png)?)
    })?;
    Ok(out)
}

/// Fit `thumb` into a `size`-pixel square, falling back to `thumb` on failure.
fn fit_or_fallback(thumb: PathBuf, size: u32) -> PathBuf {
    match fit_for_notification(&thumb, size) {
        Ok(path) => path,
        Err(e) => {
            tracing::debug!("notification art {}: {e:#}", thumb.display());
            thumb
        }
    }
}

/// Resolve a thumbnail of `url` at least `width` pixels wide (optionally fitted
/// into a `fit`-pixel square) within [`NOTIFICATION_ART_WAIT`].
pub async fn resolve_notification_thumb<F, Fut, G>(
    url: &str,
    width: u32,
    fit: Option<u32>,
    acquire_download: F,
) -> Option<PathBuf>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<G>>,
{
    let width = bucket(width);
    super::note_used(&digest(url));
    let work = async move {
        let thumb = thumb_path(url, width, false);
        let probe = thumb.clone();
        let cached = irori_core::task::spawn_blocking(move || match fit {
            Some(size) => {
                if let Some(out) = fitted_path(&probe, size)
                    && out.is_file()
                {
                    return Some(out);
                }
                if probe.is_file() {
                    return Some(fit_or_fallback(probe, size));
                }
                None
            }
            None => probe.is_file().then_some(probe),
        })
        .await
        .ok()
        .flatten();
        if let Some(ready) = cached {
            return Some(ready);
        }

        let produced = match resolve_thumb(url, width, false, acquire_download).await {
            Ok(done) => done.path,
            Err(e) => {
                tracing::debug!("notification art {url}: {e:#}");
                return None;
            }
        };
        let Some(size) = fit else {
            return Some(produced);
        };
        irori_core::task::spawn_blocking(move || fit_or_fallback(produced, size))
            .await
            .ok()
    };
    tokio::time::timeout(NOTIFICATION_ART_WAIT, work)
        .await
        .ok()
        .flatten()
}
