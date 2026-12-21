//! GPUI `ArtStore` scheduling for validated physical-media cutouts (cartridges
//! and discs) shown behind emulated game logos.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::cache::BurstGuard;
use super::scheduler::{ArtPriority, ArtScheduler, JobKey};
use super::{Art, ArtStore, DECODES, art_store, bucket, digest, original};
use crate::state::backend;
use anyhow::Result;
use gpui_kit::{App, Context, Img, SharedString, img};
use irori_core::Paths;
pub use irori_services::art_cache::physical::{
    validate_and_trim_cutout, validate_manual_physical_source,
};

/// Maximum LaunchBox/override candidates walked per game.
const MAX_CANDIDATES: usize = 4;

pub(crate) fn physical_thumb_path(url: &str, width: u32) -> PathBuf {
    Paths::get()
        .images_dir()
        .join("thumbs")
        .join(format!("{}-physical-{width}.png", digest(url)))
}

async fn produce_physical(
    url: &str,
    width: u32,
    out: PathBuf,
    scheduler: ArtScheduler,
    job_id: u64,
) -> Result<PathBuf> {
    let source = original(url, &scheduler, job_id).await?;
    let _decode = DECODES.clone().acquire_owned().await?;
    irori_core::task::spawn_blocking(move || {
        irori_services::art_cache::physical::write_physical_cutout(&source, width, &out)?;
        Ok(out)
    })
    .await?
}

impl ArtStore {
    /// Resolve the first valid transparent physical-media cutout among up to
    /// [`MAX_CANDIDATES`] `candidates` at `width` physical pixels. Opaque or
    /// invalid candidates are cached as rejected so subsequent renders advance
    /// automatically to the next candidate or fall back cleanly to `Art::Missing`.
    pub fn get_physical(
        &mut self,
        candidates: &[String],
        width: u32,
        cx: &mut Context<Self>,
    ) -> Art {
        let width = bucket(width);
        for url in candidates
            .iter()
            .filter(|u| !u.is_empty())
            .take(MAX_CANDIDATES)
        {
            let key = (SharedString::from(url.clone()), width);
            if let Some(p) = self.physical_ready.get(&key) {
                return Art::Ready(p.clone());
            }
            if self.physical_rejected.contains(&key) {
                continue;
            }
            if self.physical_pending.contains(&key) {
                return Art::Loading;
            }
            irori_services::art_cache::note_used(&digest(url));
            let thumb = physical_thumb_path(url, width);
            if thumb.is_file() {
                let p: Arc<Path> = thumb.into();
                self.physical_ready.insert(key, p.clone());
                return Art::Ready(p);
            }
            self.physical_pending.insert(key.clone());
            let scheduler = self.scheduler.clone();
            let job_id = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 0);
            let url_owned = url.clone();
            let job = backend(cx).spawn(async move {
                let res =
                    produce_physical(&url_owned, width, thumb, scheduler.clone(), job_id).await;
                scheduler.complete_without_download(job_id);
                res
            });
            let burst = BurstGuard::enter();
            cx.spawn(async move |this, cx| {
                let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
                this.update(cx, |store, cx| {
                    store.physical_pending.remove(&key);
                    let flush_now = store.pending.is_empty()
                        && store.cover_pending.is_empty()
                        && store.physical_pending.is_empty();
                    match result {
                        Ok(path) => {
                            store.physical_ready.insert(key, path.into());
                        }
                        Err(e) => {
                            tracing::debug!("physical media {}: {e:#}", key.0);
                            store.physical_rejected.insert(key);
                        }
                    }
                    store.notify_batched(flush_now, cx);
                    burst.finish(cx);
                })
                .ok();
            })
            .detach();
            return Art::Loading;
        }
        Art::Missing
    }
}

/// Validated, trimmed physical-media cutout (`Img`) ready for GPU compositing
/// behind a game's logo, or `None` while loading or when no valid cutout exists.
pub fn physical_art_img(candidates: &[String], width_px: u32, cx: &mut App) -> Option<Img> {
    if candidates.is_empty() {
        return None;
    }
    match art_store(cx).update(cx, |s, cx| s.get_physical(candidates, width_px, cx)) {
        Art::Ready(path) => Some(img(path)),
        Art::Loading | Art::Missing => None,
    }
}

/// Resolve physical-media cutout art for `game` when `iroriPhysicalMediaLogos`
/// is enabled and `game` is an emulated ROM (`Runner::Emulation`).
pub fn physical_art_for_game(
    game: &irori_core::GameInfo,
    width_px: u32,
    cx: &mut App,
) -> Option<Img> {
    if game.runner() != irori_core::Runner::Emulation
        || !crate::models(cx).settings.read(cx).app.physical_media_logos
    {
        return None;
    }
    physical_art_img(&game.art_media, width_px, cx)
}
