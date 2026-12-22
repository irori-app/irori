//! Off-UI-thread thumbnail and ambient backdrop production for [`super::ArtStore`].

use std::path::{Path, PathBuf};

use anyhow::Result;

use super::scheduler::{ArtScheduler, JobCancelled};
use super::{
    BUCKETS, DECODES, cover, digest, inflight_lock, local_path, original, original_path, resize,
    try_passthrough,
};

/// Maximum local `.svg` icon size allowed for direct vector passthrough (512 KiB).
pub(super) const MAX_LOCAL_SVG_BYTES: u64 = 512 * 1024;

pub(super) enum LocalThumbSource {
    BiggerThumb(PathBuf),
    Orig(PathBuf),
    NeedsDownload,
}

/// Return the smallest already-cached thumbnail in `thumbs_dir` wider than
/// `width` with matching alpha format (e.g. `1280.jpg` when producing `960.jpg`),
/// so downscaling avoids decoding a multi-megabyte full-resolution original.
pub(super) fn larger_cached_thumb(
    thumbs_dir: &Path,
    key_digest: &str,
    width: u32,
    keep_alpha: bool,
) -> Option<PathBuf> {
    let ext = if keep_alpha { "png" } else { "jpg" };
    BUCKETS
        .iter()
        .copied()
        .filter(|&b| b > width)
        .map(|b| thumbs_dir.join(format!("{key_digest}-{b}.{ext}")))
        .find(|p| p.is_file())
}

pub(super) fn probe_local_thumb_source(
    thumbs_dir: Option<&Path>,
    orig: &Path,
    key_digest: &str,
    width: u32,
    keep_alpha: bool,
) -> LocalThumbSource {
    if let Some(dir) = thumbs_dir
        && let Some(bigger) = larger_cached_thumb(dir, key_digest, width, keep_alpha)
    {
        return LocalThumbSource::BiggerThumb(bigger);
    }
    if orig.is_file() {
        return LocalThumbSource::Orig(orig.to_path_buf());
    }
    LocalThumbSource::NeedsDownload
}

enum DownloadProduce {
    Ready(PathBuf),
    NeedsResize(PathBuf),
}

/// Download `url` into `orig` under its per-digest lock, then attempt zero-copy
/// `try_passthrough` into `thumb` in the same blocking hop so passthrough hits
/// avoid an extra blocking thread-pool round-trip and disk re-stat.
async fn download_and_try_passthrough(
    url: &str,
    width: u32,
    keep_alpha: bool,
    thumb: &Path,
    scheduler: &ArtScheduler,
    job_id: u64,
) -> Result<DownloadProduce> {
    let orig = original_path(url);
    let key = digest(url);
    let url_lock = inflight_lock(&key);
    let _url_guard = url_lock.lock().await;
    let recheck = orig.clone();
    let thumb_probe = thumb.to_path_buf();
    let existing = irori_core::task::spawn_blocking(move || -> Result<Option<DownloadProduce>> {
        if !recheck.is_file() {
            return Ok(None);
        }
        if try_passthrough(&recheck, width, keep_alpha, &thumb_probe)? {
            return Ok(Some(DownloadProduce::Ready(thumb_probe)));
        }
        Ok(Some(DownloadProduce::NeedsResize(recheck)))
    })
    .await??;
    if let Some(done) = existing {
        return Ok(done);
    }
    let Some(_permit) = scheduler.acquire(job_id).await else {
        return Err(anyhow::Error::new(JobCancelled));
    };
    let fetch_url = cover::download_url(url);
    let bytes = irori_core::http::client()
        .get(fetch_url.as_ref())
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let write_path = orig.clone();
    let thumb_out = thumb.to_path_buf();
    irori_core::task::spawn_blocking(move || -> Result<DownloadProduce> {
        irori_core::json_store::write_bytes(&write_path, &bytes)?;
        if try_passthrough(&write_path, width, keep_alpha, &thumb_out)? {
            Ok(DownloadProduce::Ready(thumb_out))
        } else {
            Ok(DownloadProduce::NeedsResize(write_path))
        }
    })
    .await?
}

/// Download (or read) the original and write a resized thumbnail, preferring
/// to downsample from an already-cached larger thumbnail when present and
/// bypassing full pixel decode/re-encode when the source already matches the
/// target format and fits within `width`.
pub(super) async fn produce(
    url: &str,
    width: u32,
    keep_alpha: bool,
    thumb: PathBuf,
    scheduler: ArtScheduler,
    job_id: u64,
) -> Result<PathBuf> {
    if let Some(p) = local_path(url) {
        if irori_core::util::is_svg_path(&p) {
            let check = p.clone();
            anyhow::ensure!(
                irori_core::task::spawn_blocking(move || {
                    irori_core::util::validate_local_svg(&check, MAX_LOCAL_SVG_BYTES)
                })
                .await?,
                "invalid or oversized local svg: {}",
                p.display()
            );
            scheduler.complete_without_download(job_id);
            return Ok(p);
        }
        let source = if irori_services::screenshots::is_video(&p) {
            irori_services::media::posters::poster(&p).await?
        } else {
            p
        };
        return produce_from_source(source, width, keep_alpha, thumb).await;
    }
    let key_digest = digest(url);
    let thumbs_dir = thumb.parent().map(Path::to_path_buf);
    let orig = original_path(url);
    let probe = irori_core::task::spawn_blocking(move || {
        probe_local_thumb_source(thumbs_dir.as_deref(), &orig, &key_digest, width, keep_alpha)
    })
    .await?;
    match probe {
        LocalThumbSource::BiggerThumb(bigger_src) => {
            let _decode = DECODES.clone().acquire_owned().await?;
            let out = thumb.clone();
            let resized = irori_core::task::spawn_blocking(move || {
                resize(&bigger_src, width, keep_alpha, &out).map(|_| out)
            })
            .await?;
            if let Ok(done) = resized {
                return Ok(done);
            }
            let source = original(url, &scheduler, job_id).await?;
            produce_from_source(source, width, keep_alpha, thumb).await
        }
        LocalThumbSource::Orig(source) => {
            produce_from_source(source, width, keep_alpha, thumb).await
        }
        LocalThumbSource::NeedsDownload => {
            match download_and_try_passthrough(url, width, keep_alpha, &thumb, &scheduler, job_id)
                .await?
            {
                DownloadProduce::Ready(done) => Ok(done),
                DownloadProduce::NeedsResize(source) => {
                    let _decode = DECODES.clone().acquire_owned().await?;
                    irori_core::task::spawn_blocking(move || {
                        resize(&source, width, keep_alpha, &thumb).map(|_| thumb)
                    })
                    .await?
                }
            }
        }
    }
}

pub(super) async fn produce_from_source(
    source: PathBuf,
    width: u32,
    keep_alpha: bool,
    thumb: PathBuf,
) -> Result<PathBuf> {
    let passthrough_src = source.clone();
    let passthrough_out = thumb.clone();
    let reused = irori_core::task::spawn_blocking(move || {
        try_passthrough(&passthrough_src, width, keep_alpha, &passthrough_out)
    })
    .await??;
    if reused {
        return Ok(thumb);
    }
    let _decode = DECODES.clone().acquire_owned().await?;
    irori_core::task::spawn_blocking(move || {
        resize(&source, width, keep_alpha, &thumb).map(|_| thumb)
    })
    .await?
}
