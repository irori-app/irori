//! GPUI `ArtStore` scheduling for validated physical-media cutouts (cartridges
//! and discs) shown behind emulated game logos.

use gpui_kit::{App, Context, Img, SharedString, img};
use irori_services::art_cache::paths::{bucket, digest};
pub use irori_services::art_cache::physical::{
    validate_and_trim_cutout, validate_manual_physical_source,
};
use irori_services::art_cache::pipeline;

use super::cache::BurstGuard;
use super::scheduler::{ArtPriority, JobKey};
use super::{Art, ArtStore, UrlKeyLookup, UrlKeyRef, UrlWidthKey, acquire_download, art_store};
use crate::state::backend;

/// Maximum LaunchBox/override candidates walked per game.
const MAX_CANDIDATES: usize = 4;

impl ArtStore {
    /// Resolve the first valid transparent physical-media cutout among up to
    /// [`MAX_CANDIDATES`] `candidates` at `width` physical pixels off the UI
    /// thread. Opaque or invalid candidates are cached as rejected so
    /// subsequent renders advance automatically to the next candidate or fall
    /// back cleanly to `Art::Missing`.
    pub(crate) fn get_physical(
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
            let lookup = UrlKeyRef(url.as_str(), width);
            let lookup_ref: &dyn UrlKeyLookup<_> = &lookup;
            if let Some(p) = self.physical_ready.get(lookup_ref) {
                return Art::Ready(p.clone());
            }
            if self.physical_rejected.contains(lookup_ref) {
                continue;
            }
            if self.physical_pending.contains(lookup_ref) {
                return Art::Loading;
            }
            let key = UrlWidthKey::new(SharedString::from(url.clone()), width);
            irori_services::art_cache::note_used(&digest(url));
            self.physical_pending.insert(key.clone());
            let scheduler = self.scheduler.clone();
            let job_id = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 0);
            let url_owned = key.url.clone();
            let job = backend(cx).spawn(async move {
                let sched_dl = scheduler.clone();
                let res = pipeline::resolve_physical(&url_owned, width, move || async move {
                    acquire_download(&sched_dl, job_id).await
                })
                .await;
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
                        Ok(done) => {
                            store.physical_ready.insert(key, done.path.into());
                        }
                        Err(e) => {
                            tracing::debug!("physical media {}: {e:#}", key.url);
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
