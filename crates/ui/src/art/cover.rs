//! Aspect-aware `ObjectFit::Cover` thumbnail sizing and scheduling for
//! [`ArtStore`]. Disk probing, download, and resizing run off the UI thread in
//! [`irori_services::art_cache::pipeline::resolve_cover`].

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Context, SharedString};
use irori_services::art_cache::paths::{BUCKETS, bucket, cover_required_width, digest};
use irori_services::art_cache::pipeline;

use super::cache::BurstGuard;
use super::scheduler::{ArtPriority, JobKey};
use super::{
    Art, ArtKey, ArtStore, CoverKey, UrlKeyLookup, UrlKeyRef, acquire_download, art_store,
};
use crate::state::backend;

/// Settle delay before flushing newly discovered aspect ratios to disk.
const ASPECT_SAVE_DELAY: Duration = Duration::from_secs(2);

/// Warm the disk cache and in-memory cover lookup for `url` without mounting
/// an image element yet (used to prefetch adjacent Big Picture hero backdrops).
pub fn prefetch_cover(url: &str, box_w: u32, box_h: u32, keep_alpha: bool, cx: &mut App) {
    if url.is_empty() || backend(cx).activity.busy() {
        return;
    }
    art_store(cx).update(cx, |s, cx| {
        drop(s.get_cover_with_priority(url, box_w, box_h, keep_alpha, ArtPriority::Prefetch, cx));
    });
}

/// Non-blocking lookup of a cover's cached `height / width` aspect ratio from
/// the in-memory `aspects.json` index (never performs synchronous disk I/O).
pub fn cached_aspect(url: &str, cx: &App) -> Option<f32> {
    if url.is_empty() {
        return None;
    }
    let store = cx.try_global::<super::ArtStoreHandle>()?;
    let s = store.0.read(cx);
    if let Some(known) = s.aspects.get(url).copied() {
        return known;
    }
    s.aspects_by_digest.get(&digest(url)).copied()
}

impl ArtStore {
    /// Track the active UI render pass so unstarted off-screen downloads can be
    /// pruned once the frame finishes (matching `LruImageCache`'s paint pass).
    pub(super) fn begin_render_pass(&mut self, cx: &mut Context<Self>) -> u64 {
        if !self.in_render_pass {
            self.render_gen = self.render_gen.wrapping_add(1);
            self.in_render_pass = true;
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                weak.update(cx, |store, _| store.end_render_pass()).ok();
            });
        }
        self.render_gen
    }

    fn end_render_pass(&mut self) {
        self.in_render_pass = false;
        let pruned = self.scheduler.prune_stale(self.render_gen);
        for key in pruned {
            match key {
                JobKey::Thumb { url, width, alpha } => {
                    let art_key = ArtKey::new(url, (width, alpha));
                    self.pending.remove(&art_key);
                    self.stood_in.remove(&art_key);
                }
                JobKey::Cover { url, alpha } => {
                    let cover_key = CoverKey::new(url, alpha);
                    self.cover_pending.remove(&cover_key);
                    self.cover_stood_in.remove(&cover_key);
                }
                JobKey::Ambient => {}
            }
        }
        if self.pending.is_empty() && self.cover_pending.is_empty() {
            self.shrink_transient();
        }
    }

    /// Merge persisted aspect ratios loaded asynchronously at startup into RAM.
    pub(super) fn hydrate_aspects(&mut self, loaded: HashMap<String, f32>) {
        if loaded.is_empty() {
            return;
        }
        for (digest_key, aspect) in loaded {
            self.aspects_by_digest.entry(digest_key).or_insert(aspect);
        }
    }

    /// Record a newly learned aspect ratio and schedule a debounced disk flush.
    pub(super) fn record_aspect(
        &mut self,
        url: &SharedString,
        aspect: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        self.aspects.insert(url.clone(), aspect);
        self.aspect_wanted.remove(url);
        if let Some(a) = aspect
            && a.is_finite()
            && a > 0.0
        {
            let key = digest(url);
            if self
                .aspects_by_digest
                .get(&key)
                .is_none_or(|prev| (*prev - a).abs() > 1e-4)
            {
                self.aspects_by_digest.insert(key, a);
                self.schedule_aspect_save(cx);
            }
        }
    }

    pub(super) fn schedule_aspect_save(&mut self, cx: &mut Context<Self>) {
        let Some(backend) = crate::state::try_backend(cx) else {
            return;
        };
        self.aspects_save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ASPECT_SAVE_DELAY).await;
            let snapshot = this
                .read_with(cx, |store, _| store.aspects_by_digest.clone())
                .ok();
            if let Some(map) = snapshot {
                let save_job = backend
                    .spawn_blocking(move || irori_services::art_cache::aspects::save_aspects(&map));
                if let Err(e) = save_job.await.map_err(anyhow::Error::from).and_then(|r| r) {
                    tracing::debug!("saving art aspect index: {e:#}");
                }
            }
        }));
    }

    /// Art for `url` sized to fill a `box_w x box_h` physical-pixel container
    /// under `ObjectFit::Cover` without upscaling either axis.
    pub fn get_cover(
        &mut self,
        url: &str,
        box_w: u32,
        box_h: u32,
        keep_alpha: bool,
        cx: &mut Context<Self>,
    ) -> Art {
        self.get_cover_with_priority(url, box_w, box_h, keep_alpha, ArtPriority::Visible, cx)
    }

    pub(super) fn get_cover_with_priority(
        &mut self,
        url: &str,
        box_w: u32,
        box_h: u32,
        keep_alpha: bool,
        priority: ArtPriority,
        cx: &mut Context<Self>,
    ) -> Art {
        if url.is_empty() {
            return Art::Missing;
        }
        if let Some(known) = self.aspects.get(url).copied() {
            let width = match known {
                Some(aspect) => cover_required_width(box_w, box_h, aspect),
                None => box_w,
            };
            return self.get_with_priority(url, width, keep_alpha, priority, cx);
        }
        let key_digest = digest(url);
        if let Some(&aspect) = self.aspects_by_digest.get(&key_digest) {
            self.aspects
                .insert(SharedString::from(url.to_string()), Some(aspect));
            let width = cover_required_width(box_w, box_h, aspect);
            return self.get_with_priority(url, width, keep_alpha, priority, cx);
        }
        let lookup = UrlKeyRef(url, keep_alpha);
        let lookup_ref: &dyn UrlKeyLookup<_> = &lookup;
        let now = Instant::now();
        if self.cover_failed.is_blocked(lookup_ref, now) {
            return Art::Missing;
        }
        let render_gen = if priority == ArtPriority::Visible {
            self.begin_render_pass(cx)
        } else {
            self.render_gen
        };
        if let Some((existing, pending)) = self.cover_pending.get_key_value(lookup_ref) {
            pending.touch(priority);
            let job_key = JobKey::Cover {
                url: existing.url.clone(),
                alpha: keep_alpha,
            };
            self.scheduler.touch(&job_key, priority, render_gen);
            return self.cover_stand_in_or_loading(
                url,
                keep_alpha,
                box_w,
                Some(existing.url.clone()),
            );
        }
        let cover_key = CoverKey::new(SharedString::from(url.to_string()), keep_alpha);
        let job_key = JobKey::Cover {
            url: cover_key.url.clone(),
            alpha: keep_alpha,
        };
        irori_services::art_cache::note_used(&key_digest);
        let shown =
            self.cover_stand_in_or_loading(url, keep_alpha, box_w, Some(cover_key.url.clone()));
        let b = backend(cx);
        let scheduler = self.scheduler.clone();
        let Some(pending) = scheduler.schedule(job_key, priority, render_gen, &b.activity) else {
            return shown;
        };
        let job_id = pending.id;
        self.cover_pending
            .insert(cover_key.clone(), pending.clone());
        let url_owned = cover_key.url.clone();
        let job = b.spawn(async move {
            let sched_dl = scheduler.clone();
            let res = pending
                .run(pipeline::resolve_cover(
                    &url_owned,
                    box_w,
                    box_h,
                    keep_alpha,
                    move || async move { acquire_download(&sched_dl, job_id).await },
                ))
                .await;
            scheduler.complete_without_download(job_id);
            res
        });
        let burst = BurstGuard::enter();
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            this.update(cx, |store, cx| {
                if store
                    .cover_pending
                    .get(&cover_key)
                    .is_none_or(|job| job.id != job_id)
                {
                    burst.finish(cx);
                    return;
                }
                let pending = store.cover_pending.remove(&cover_key);
                let flush_now = store.pending.is_empty() && store.cover_pending.is_empty();
                let stood_in = store.cover_stood_in.remove(&cover_key);
                if pending.is_some_and(|job| job.discard(&result)) {
                    irori_core::activity_metrics::count(|m| &m.discarded);
                    store.notify_batched(flush_now, cx);
                    burst.finish(cx);
                    return;
                }
                match result {
                    Ok(done) => {
                        store.record_aspect(&cover_key.url, done.aspect, cx);
                        let art_key = ArtKey::new(cover_key.url.clone(), (done.width, keep_alpha));
                        if !done.from_disk && !stood_in {
                            store.arrived.insert(art_key.clone(), Instant::now());
                        }
                        let path: Arc<Path> = done.path.into();
                        store.note_shown(&art_key.url, &path, cx);
                        store.ready.insert(art_key, path);
                    }
                    Err(e) => {
                        tracing::debug!("art {}: {e:#}", cover_key.url);
                        store
                            .cover_failed
                            .record_error(cover_key, &e, Instant::now());
                    }
                }
                store.notify_batched(flush_now, cx);
                burst.finish(cx);
            })
            .ok();
        })
        .detach();
        shown
    }

    /// Whether the cover thumbnail for these arguments arrived moments ago.
    pub fn is_fresh_cover(&mut self, url: &str, box_w: u32, box_h: u32, keep_alpha: bool) -> bool {
        if self.arrived.is_empty() {
            return false;
        }
        let Some(known) = self.aspects.get(url).copied() else {
            return false;
        };
        let width = match known {
            Some(aspect) => cover_required_width(box_w, box_h, aspect),
            None => box_w,
        };
        self.is_fresh(url, width, keep_alpha)
    }

    fn cover_stand_in_or_loading(
        &mut self,
        url: &str,
        alpha: bool,
        box_w: u32,
        owned_url: Option<SharedString>,
    ) -> Art {
        let target = bucket(box_w);
        let at = |width: u32| {
            let lookup = UrlKeyRef(url, (width, alpha));
            self.ready.get(&lookup as &dyn UrlKeyLookup<_>)
        };
        let stand_in = BUCKETS
            .iter()
            .rev()
            .filter(|w| **w >= target)
            .find_map(|w| at(*w))
            .or_else(|| {
                BUCKETS
                    .iter()
                    .rev()
                    .filter(|w| **w < target)
                    .find_map(|w| at(*w))
            })
            .cloned();
        match stand_in {
            Some(path) => {
                let lookup = UrlKeyRef(url, alpha);
                if !self
                    .cover_stood_in
                    .contains(&lookup as &dyn UrlKeyLookup<_>)
                {
                    let key_url = owned_url.unwrap_or_else(|| SharedString::from(url.to_string()));
                    self.cover_stood_in.insert(CoverKey::new(key_url, alpha));
                }
                Art::Ready(path)
            }
            None => Art::Loading,
        }
    }
}

#[cfg(test)]
mod tests;
