//! Art for desktop notifications: the game's thumbnail, made or found off
//! the UI thread within a short wait, and a small copy fitted for the
//! notification server.

use anyhow::{Context as _, Result};
use gpui_kit::{App, Task};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::scheduler::{ArtPriority, ArtScheduler, JobKey};
use super::{bucket, digest, produce, thumb_path, try_art_store};

/// Square side length used for fitted Linux desktop notification thumbnails.
pub(crate) const NOTIFICATION_FIT_SIZE: u32 = 96;

/// How long a desktop notification waits for its picture before it shows
/// without one.
const NOTIFICATION_ART_WAIT: Duration = Duration::from_secs(4);

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Path of the fitted square PNG derived from `thumb`, if `thumb` has a UTF-8 stem.
pub(super) fn fitted_path(thumb: &Path, size: u32) -> Option<PathBuf> {
    let stem = thumb.file_stem().and_then(|s| s.to_str())?;
    Some(thumb.with_file_name(format!("{stem}-notify{size}.png")))
}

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
    let Some(backend) = crate::state::try_backend(cx) else {
        return Task::ready(None);
    };
    let url = url.to_owned();
    let width = bucket(width);
    irori_services::art_cache::note_used(&digest(&url));
    let scheduler =
        try_art_store(cx).map_or_else(|| ArtScheduler::new(1), |s| s.read(cx).scheduler.clone());
    let job = backend.spawn(async move {
        let work = async move {
            let thumb = thumb_path(&url, width, false);
            // Hot path: check disk cache (and fit immediately if the base thumb
            // is already present) in one blocking hop instead of two.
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

            let job_id = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 0);
            let produced = produce(&url, width, false, thumb, scheduler.clone(), job_id).await;
            scheduler.complete_without_download(job_id);
            let thumb = match produced {
                Ok(path) => path,
                Err(e) => {
                    tracing::debug!("notification art {url}: {e:#}");
                    return None;
                }
            };
            let Some(size) = fit else {
                return Some(thumb);
            };
            irori_core::task::spawn_blocking(move || fit_or_fallback(thumb, size))
                .await
                .ok()
        };
        tokio::time::timeout(NOTIFICATION_ART_WAIT, work)
            .await
            .ok()
            .flatten()
    });
    cx.background_executor()
        .spawn(async move { job.await.ok().flatten() })
}

fn fit_or_fallback(thumb: PathBuf, size: u32) -> PathBuf {
    match fit_for_notification(&thumb, size) {
        Ok(path) => path,
        Err(e) => {
            tracing::debug!("notification art {}: {e:#}", thumb.display());
            thumb
        }
    }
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
    let stem = thumb
        .file_stem()
        .and_then(|s| s.to_str())
        .context("thumbnail has no file name")?;
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = thumb.with_file_name(format!(
        "{stem}-notify{size}.{}.{seq}.tmp",
        std::process::id()
    ));
    let write_res = square
        .save_with_format(&tmp, image::ImageFormat::Png)
        .map_err(anyhow::Error::from)
        .and_then(|()| std::fs::rename(&tmp, &out).map_err(anyhow::Error::from));
    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_res?;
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
