//! Art for desktop notifications: the game's thumbnail, made or found off
//! the UI thread within a short wait, and a small copy fitted for the
//! notification server.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use gpui_kit::{App, Task};
use tokio::sync::Semaphore;

use super::{bucket, digest, produce, thumb_path, try_art_store};

/// How long a desktop notification waits for its picture before it shows
/// without one.
const NOTIFICATION_ART_WAIT: Duration = Duration::from_secs(4);

/// A thumbnail of `url` at least `width` pixels wide for a desktop
/// notification: the one on disk, or one made off the UI thread. With `fit`,
/// a copy of it fitted in a `fit`-pixel square (see [`fit_for_notification`]).
/// `None` when it isn't ready within [`NOTIFICATION_ART_WAIT`].
pub(crate) fn notification_thumb(
    url: &str,
    width: u32,
    fit: Option<u32>,
    cx: &App,
) -> Task<Option<PathBuf>> {
    let url = url.to_owned();
    let width = bucket(width);
    irori_services::art_cache::note_used(&digest(&url));
    let permits = try_art_store(cx).map_or_else(
        || Arc::new(Semaphore::new(1)),
        |s| s.read(cx).downloads.clone(),
    );
    let job = crate::state::run_infallible(cx, async move {
        let thumb = thumb_path(&url, width, false);
        let probe = thumb.clone();
        let thumb = if irori_core::task::spawn_blocking(move || probe.is_file())
            .await
            .unwrap_or(false)
        {
            thumb
        } else {
            let made = produce(&url, width, false, thumb, permits);
            match tokio::time::timeout(NOTIFICATION_ART_WAIT, made).await {
                Ok(Ok(path)) => path,
                Ok(Err(e)) => {
                    tracing::debug!("notification art {url}: {e:#}");
                    return None;
                }
                Err(_) => return None,
            }
        };
        let Some(size) = fit else {
            return Some(thumb);
        };
        let made = irori_core::task::spawn_blocking(move || {
            fit_for_notification(&thumb, size).map_err(|e| (thumb, e))
        })
        .await
        .ok()?;
        Some(match made {
            Ok(path) => path,
            Err((thumb, e)) => {
                tracing::debug!("notification art {}: {e:#}", thumb.display());
                thumb
            }
        })
    });
    cx.background_executor()
        .spawn(async move { job.await.flatten() })
}

/// A copy of the thumbnail at `thumb` fitted in a `size`-pixel square, as a
/// PNG beside it (`<thumb>-notify<size>.png`, cleaned up with its art).
/// Notification servers draw art small (48 px on KDE Plasma) and shrink what
/// they get in one pass, which turns a picture several times too big jagged;
/// shrunk here with a sharp filter to about twice the size they show, it
/// stays smooth on both normal and HiDPI screens. Plasma also stretches the
/// picture to fill its square box, so a cover is centered on a clear square
/// rather than squashed.
fn fit_for_notification(thumb: &Path, size: u32) -> Result<PathBuf> {
    let stem = thumb
        .file_stem()
        .and_then(|s| s.to_str())
        .context("thumbnail has no file name")?;
    let out = thumb.with_file_name(format!("{stem}-notify{size}.png"));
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
    let mut square = image::RgbaImage::new(size, size);
    image::imageops::overlay(
        &mut square,
        &art.to_rgba8(),
        i64::from((size - art.width().min(size)) / 2),
        i64::from((size - art.height().min(size)) / 2),
    );
    let tmp = out.with_extension("tmp");
    square.save_with_format(&tmp, image::ImageFormat::Png)?;
    std::fs::rename(&tmp, &out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_art_is_fitted_once_in_a_square() {
        let dir = tempfile::tempdir().expect("temp dir");
        let thumb = dir.path().join("0123456789abcdef01234567-160.jpg");
        image::RgbImage::from_pixel(160, 240, image::Rgb([200, 80, 40]))
            .save(&thumb)
            .expect("write thumb");

        let fitted = fit_for_notification(&thumb, 96).expect("fitted");
        assert_eq!(
            fitted.file_name().and_then(|n| n.to_str()),
            Some("0123456789abcdef01234567-160-notify96.png")
        );
        let img = image::open(&fitted).expect("decode").to_rgba8();
        assert_eq!(img.dimensions(), (96, 96), "a square, which servers fill");
        assert_eq!(img.get_pixel(0, 48)[3], 0, "clear beside the cover");
        assert_eq!(img.get_pixel(48, 48)[3], 255, "the cover, centered");
        assert_eq!(
            img.get_pixel(17, 48)[3],
            255,
            "64 px wide: 16 clear each side"
        );
        assert_eq!(img.get_pixel(15, 48)[3], 0);

        std::fs::remove_file(&thumb).expect("remove thumb");
        assert_eq!(
            fit_for_notification(&thumb, 96).ok(),
            Some(fitted),
            "made once, then reused"
        );
    }
}
