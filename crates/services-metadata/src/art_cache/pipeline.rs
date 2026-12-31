//! Async off-UI-thread download, disk-cache probe, thumbnail resize, cover
//! sizing, physical cutout, and aspect-reading pipelines for [`super`].

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use once_cell::sync::Lazy;
use tokio::sync::Semaphore;

use super::encode::{resize, try_passthrough};
use super::paths::{
    BUCKETS, MAX_LOCAL_SVG_BYTES, aspect_of, bucket, cover_required_width, digest, download_url,
    original_path, physical_thumb_path, resolve_local_path, resolve_local_path_blocking,
    thumb_path,
};
use super::physical::write_physical_cutout;

/// Concurrent decodes. A full-size store image decodes to tens of MiB, so this
/// bounds peak memory (results are cached on disk; this only paces first loads).
const MAX_DECODES: usize = 6;
/// Maximum response body accepted for downloaded art originals (32 MiB).
pub(crate) const MAX_ART_BYTES: u64 = 32 * 1024 * 1024;
/// Per-request timeout for art downloads so stalled CDNs cannot pin slots.
const ART_FETCH_TIMEOUT: Duration = Duration::from_secs(30);

pub static DECODES: Lazy<Arc<Semaphore>> = Lazy::new(|| Arc::new(Semaphore::new(MAX_DECODES)));

/// Per-digest in-flight locks so concurrent callers requesting the same URL
/// share a single network download and never race on the `.tmp` write.
static INFLIGHT_DOWNLOADS: Lazy<
    parking_lot::Mutex<HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>,
> = Lazy::new(Default::default);

pub(crate) fn inflight_lock(key: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut map = INFLIGHT_DOWNLOADS.lock();
    if let Some(existing) = map.get(key).and_then(std::sync::Weak::upgrade) {
        return existing;
    }
    if map.len() > 256 {
        map.retain(|_, v| v.strong_count() > 0);
    }
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    map.insert(key.to_owned(), Arc::downgrade(&lock));
    lock
}

/// Result of resolving a width-bucketed thumbnail or physical-media cutout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProducedThumb {
    pub path: PathBuf,
    /// `true` when satisfied directly from an already-cached disk file so the
    /// UI can present it immediately without a first-arrival fade.
    pub from_disk: bool,
}

/// Result of resolving an aspect-aware `ObjectFit::Cover` thumbnail.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverProduced {
    pub path: PathBuf,
    pub width: u32,
    pub aspect: Option<f32>,
    pub from_disk: bool,
}

/// Best local source available on disk before falling back to a network download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalThumbSource {
    BiggerThumb(PathBuf),
    Orig(PathBuf),
    NeedsDownload,
}

/// Return the smallest already-cached thumbnail in `thumbs_dir` wider than
/// `width` with matching alpha format (e.g. `1280.jpg` when producing `960.jpg`),
/// so downscaling avoids decoding a multi-megabyte full-resolution original.
pub fn larger_cached_thumb(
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

/// Probe `thumbs_dir` and `orig` for an existing local source before downloading.
pub fn probe_local_thumb_source(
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

/// Read only the image header of `path` to compute its `height / width` aspect ratio.
pub fn read_aspect(path: &Path) -> Option<f32> {
    image::image_dimensions(path)
        .ok()
        .and_then(|(w, h)| aspect_of(w, h))
}

/// Download `url` with offline check, per-request timeout, and strict byte cap.
pub(super) async fn fetch_art_bytes(url: &str, max_bytes: u64) -> Result<Vec<u8>> {
    irori_core_io::net::ensure_online()?;
    let fetch_url = download_url(url);
    let mut resp = irori_core_io::http::client()
        .get(fetch_url.as_ref())
        .timeout(ART_FETCH_TIMEOUT)
        .send()
        .await?
        .error_for_status()?;
    if let Some(len) = resp.content_length()
        && len > max_bytes
    {
        bail!("art download exceeds {max_bytes} B limit ({len} B)");
    }
    let prealloc = resp
        .content_length()
        .and_then(|n| usize::try_from(n.min(256 * 1024)).ok())
        .unwrap_or(0);
    let mut bytes = Vec::with_capacity(prealloc);
    while let Some(chunk) = resp.chunk().await? {
        if (bytes.len() as u64).saturating_add(chunk.len() as u64) > max_bytes {
            bail!("art download exceeds {max_bytes} B limit");
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        bail!("art download returned empty body");
    }
    Ok(bytes)
}

/// The original of `url` on disk, downloading it on first use. A local clip's
/// original is its poster frame. Calls `acquire_download` only when a network
/// fetch is needed and drops the returned guard as soon as the bytes are saved.
pub async fn original<F, Fut, G>(url: &str, acquire_download: F) -> Result<PathBuf>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<G>>,
{
    if let Some(p) = resolve_local_path(url).await {
        if is_video_path(&p) {
            return crate::media::posters::poster(&p).await;
        }
        return Ok(p);
    }
    if url
        .trim()
        .starts_with(irori_core_io::desktop_apps::XDG_ICON_PREFIX)
    {
        bail!("unresolved XDG icon: {url}");
    }
    let orig = original_path(url);
    let check_path = orig.clone();
    if irori_core::task::spawn_blocking(move || check_path.is_file())
        .await
        .unwrap_or(false)
    {
        return Ok(orig);
    }
    let key = digest(url);
    let url_lock = inflight_lock(&key);
    let _url_guard = url_lock.lock().await;
    let recheck = orig.clone();
    if irori_core::task::spawn_blocking(move || recheck.is_file())
        .await
        .unwrap_or(false)
    {
        return Ok(orig);
    }
    let _permit = acquire_download().await?;
    let bytes = fetch_art_bytes(url, MAX_ART_BYTES).await?;
    let write_path = orig.clone();
    irori_core::task::spawn_blocking(move || {
        irori_core_io::json_store::write_bytes(&write_path, &bytes)
    })
    .await??;
    Ok(orig)
}

enum DownloadProduce {
    Ready(PathBuf),
    NeedsResize(PathBuf),
}

async fn download_and_try_passthrough<F, Fut, G>(
    url: &str,
    width: u32,
    keep_alpha: bool,
    thumb: &Path,
    acquire_download: F,
) -> Result<DownloadProduce>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<G>>,
{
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
    let _permit = acquire_download().await?;
    let bytes = fetch_art_bytes(url, MAX_ART_BYTES).await?;
    let write_path = orig.clone();
    let thumb_out = thumb.to_path_buf();
    irori_core::task::spawn_blocking(move || -> Result<DownloadProduce> {
        irori_core_io::json_store::write_bytes(&write_path, &bytes)?;
        if try_passthrough(&write_path, width, keep_alpha, &thumb_out)? {
            Ok(DownloadProduce::Ready(thumb_out))
        } else {
            Ok(DownloadProduce::NeedsResize(write_path))
        }
    })
    .await?
}

/// Produce `thumb` from a local `source` file via zero-decode passthrough or resize.
pub async fn produce_from_source(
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

/// Probe disk cache first in `spawn_blocking` (`from_disk: true`), or produce
/// the thumbnail at `width` (already bucketed) via local downscale/passthrough
/// or network download (`from_disk: false`).
pub async fn resolve_thumb<F, Fut, G>(
    url: &str,
    width: u32,
    keep_alpha: bool,
    acquire_download: F,
) -> Result<ProducedThumb>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<G>>,
{
    let thumb = thumb_path(url, width, keep_alpha);
    if let Some(p) = resolve_local_path(url).await {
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
            return Ok(ProducedThumb {
                path: p,
                from_disk: true,
            });
        }
        let probe_thumb = thumb.clone();
        if irori_core::task::spawn_blocking(move || probe_thumb.is_file()).await? {
            return Ok(ProducedThumb {
                path: thumb,
                from_disk: true,
            });
        }
        let source = if is_video_path(&p) {
            crate::media::posters::poster(&p).await?
        } else {
            p
        };
        let path = produce_from_source(source, width, keep_alpha, thumb).await?;
        return Ok(ProducedThumb {
            path,
            from_disk: false,
        });
    }
    if url
        .trim()
        .starts_with(irori_core_io::desktop_apps::XDG_ICON_PREFIX)
    {
        bail!("unresolved XDG icon: {url}");
    }

    let key_digest = digest(url);
    let thumbs_dir = thumb.parent().map(Path::to_path_buf);
    let orig = original_path(url);
    let probe_thumb = thumb.clone();
    let probe = irori_core::task::spawn_blocking(move || {
        if probe_thumb.is_file() {
            return None;
        }
        Some(probe_local_thumb_source(
            thumbs_dir.as_deref(),
            &orig,
            &key_digest,
            width,
            keep_alpha,
        ))
    })
    .await?;

    let Some(source_kind) = probe else {
        return Ok(ProducedThumb {
            path: thumb,
            from_disk: true,
        });
    };

    let path = match source_kind {
        LocalThumbSource::BiggerThumb(bigger_src) => {
            if let Ok(done) =
                produce_from_source(bigger_src, width, keep_alpha, thumb.clone()).await
            {
                done
            } else {
                let source = original(url, acquire_download).await?;
                produce_from_source(source, width, keep_alpha, thumb).await?
            }
        }
        LocalThumbSource::Orig(source) => {
            produce_from_source(source, width, keep_alpha, thumb).await?
        }
        LocalThumbSource::NeedsDownload => {
            match download_and_try_passthrough(url, width, keep_alpha, &thumb, acquire_download)
                .await?
            {
                DownloadProduce::Ready(done) => done,
                DownloadProduce::NeedsResize(source) => {
                    let _decode = DECODES.clone().acquire_owned().await?;
                    irori_core::task::spawn_blocking(move || {
                        resize(&source, width, keep_alpha, &thumb).map(|_| thumb)
                    })
                    .await??
                }
            }
        }
    };
    Ok(ProducedThumb {
        path,
        from_disk: false,
    })
}

/// Probe disk cache for a validated physical-media cutout first, or produce it
/// off the UI thread.
pub async fn resolve_physical<F, Fut, G>(
    url: &str,
    width: u32,
    acquire_download: F,
) -> Result<ProducedThumb>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<G>>,
{
    let out = physical_thumb_path(url, width);
    let probe = out.clone();
    if irori_core::task::spawn_blocking(move || probe.is_file()).await? {
        return Ok(ProducedThumb {
            path: out,
            from_disk: true,
        });
    }
    let source = original(url, acquire_download).await?;
    let _decode = DECODES.clone().acquire_owned().await?;
    let path = irori_core::task::spawn_blocking(move || -> Result<PathBuf> {
        write_physical_cutout(&source, width, &out)?;
        Ok(out)
    })
    .await??;
    Ok(ProducedThumb {
        path,
        from_disk: false,
    })
}

enum DiskCoverProbe {
    Hit {
        path: PathBuf,
        width: u32,
        aspect: f32,
    },
    Aspect(f32),
    Miss,
}

fn read_existing_aspect(url: &str, keep_alpha: bool) -> Option<f32> {
    if let Some(p) = resolve_local_path_blocking(url) {
        if is_video_path(&p) {
            return None;
        }
        return read_aspect(&p);
    }
    let orig = original_path(url);
    if orig.is_file()
        && let Some(aspect) = read_aspect(&orig)
    {
        return Some(aspect);
    }
    let key_digest = digest(url);
    let thumbs_dir = irori_core::Paths::get().images_dir().join("thumbs");
    let ext = if keep_alpha { "png" } else { "jpg" };
    BUCKETS
        .iter()
        .rev()
        .copied()
        .map(|b| thumbs_dir.join(format!("{key_digest}-{b}.{ext}")))
        .find(|p| p.is_file())
        .and_then(|p| read_aspect(&p))
}

fn probe_disk_cover(url: &str, box_w: u32, box_h: u32, keep_alpha: bool) -> DiskCoverProbe {
    let Some(aspect) = read_existing_aspect(url, keep_alpha) else {
        return DiskCoverProbe::Miss;
    };
    let width = bucket(cover_required_width(box_w, box_h, aspect));
    let thumb = thumb_path(url, width, keep_alpha);
    if thumb.is_file() {
        DiskCoverProbe::Hit {
            path: thumb,
            width,
            aspect,
        }
    } else {
        DiskCoverProbe::Aspect(aspect)
    }
}

enum CoverAfterDownload {
    Ready(CoverProduced),
    NeedsResize {
        thumb: PathBuf,
        width: u32,
        aspect: Option<f32>,
    },
}

fn prepare_downloaded_cover(
    url: &str,
    source: &Path,
    box_w: u32,
    box_h: u32,
    keep_alpha: bool,
) -> Result<CoverAfterDownload> {
    let aspect = read_aspect(source);
    let required = aspect.map_or(box_w, |a| cover_required_width(box_w, box_h, a));
    let width = bucket(required);
    let thumb = thumb_path(url, width, keep_alpha);
    if thumb.is_file() {
        return Ok(CoverAfterDownload::Ready(CoverProduced {
            path: thumb,
            width,
            aspect,
            from_disk: true,
        }));
    }
    if try_passthrough(source, width, keep_alpha, &thumb)? {
        return Ok(CoverAfterDownload::Ready(CoverProduced {
            path: thumb,
            width,
            aspect,
            from_disk: false,
        }));
    }
    Ok(CoverAfterDownload::NeedsResize {
        thumb,
        width,
        aspect,
    })
}

/// Resolve the exact `ObjectFit::Cover` bucket for `url` inside `box_w x box_h`
/// off the UI thread, reusing an existing disk thumbnail without decoding when
/// already present and producing only the height-sufficient bucket otherwise.
pub async fn resolve_cover<F, Fut, G>(
    url: &str,
    box_w: u32,
    box_h: u32,
    keep_alpha: bool,
    acquire_download: F,
) -> Result<CoverProduced>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<G>>,
{
    if let Some(local) = resolve_local_path(url)
        .await
        .filter(|p| irori_core::util::is_svg_path(p))
    {
        let check = local.clone();
        anyhow::ensure!(
            irori_core::task::spawn_blocking(move || {
                irori_core::util::validate_local_svg(&check, MAX_LOCAL_SVG_BYTES)
            })
            .await?,
            "invalid or oversized local svg: {}",
            local.display()
        );
        return Ok(CoverProduced {
            path: local,
            width: bucket(box_w),
            aspect: Some(1.0),
            from_disk: true,
        });
    }
    let probe_url = url.to_string();
    let probe = irori_core::task::spawn_blocking(move || {
        probe_disk_cover(&probe_url, box_w, box_h, keep_alpha)
    })
    .await?;

    match probe {
        DiskCoverProbe::Hit {
            path,
            width,
            aspect,
        } => Ok(CoverProduced {
            path,
            width,
            aspect: Some(aspect),
            from_disk: true,
        }),
        DiskCoverProbe::Aspect(aspect) => {
            let width = bucket(cover_required_width(box_w, box_h, aspect));
            let done = resolve_thumb(url, width, keep_alpha, acquire_download).await?;
            Ok(CoverProduced {
                path: done.path,
                width,
                aspect: Some(aspect),
                from_disk: done.from_disk,
            })
        }
        DiskCoverProbe::Miss => {
            let source = original(url, acquire_download).await?;
            let prep_url = url.to_string();
            let prep_src = source.clone();
            let prepared = irori_core::task::spawn_blocking(move || {
                prepare_downloaded_cover(&prep_url, &prep_src, box_w, box_h, keep_alpha)
            })
            .await??;
            match prepared {
                CoverAfterDownload::Ready(done) => Ok(done),
                CoverAfterDownload::NeedsResize {
                    thumb,
                    width,
                    aspect,
                } => {
                    let _decode = DECODES.clone().acquire_owned().await?;
                    let path = irori_core::task::spawn_blocking(move || {
                        resize(&source, width, keep_alpha, &thumb).map(|_| thumb)
                    })
                    .await??;
                    Ok(CoverProduced {
                        path,
                        width,
                        aspect,
                        from_disk: false,
                    })
                }
            }
        }
    }
}

fn is_video_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mp4" | "webm" | "mkv" | "mov" | "avi" | "m4v"
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unresolved_xdg_icon_bails_before_download_in_original_and_resolve_thumb() {
        let url = "xdg-icon:irori-nonexistent-pipeline-icon-1311";
        let orig = original::<_, _, ()>(url, || async {
            panic!("original must not attempt download for unresolved xdg-icon")
        })
        .await;
        assert!(orig.is_err());

        let thumb = resolve_thumb::<_, _, ()>(url, 160, true, || async {
            panic!("resolve_thumb must not attempt download for unresolved xdg-icon")
        })
        .await;
        assert!(thumb.is_err());
    }
}
