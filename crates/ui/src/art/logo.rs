//! GPUI `ArtStore` scheduling for alpha-trimmed game logos (`-logo-{width}.png`)
//! with cached-only fast-path lookups during focus-settle delays and persisted
//! trimmed aspect ratios for equal-visual-area sizing (zero sync UI disk I/O).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use gpui_kit::{Context, SharedString};
use irori_services::art_cache::paths::{bucket, digest};
use irori_services_media_tuning::logo_art::{self, LogoTone, logo_aspect_key};

use super::cache::BurstGuard;
use super::scheduler::{ArtPriority, JobKey};
use super::{Art, ArtStore, UrlKeyLookup, UrlKeyRef, UrlWidthKey, acquire_download};
use crate::state::backend;

#[derive(Default)]
pub(super) struct LogoCache {
    pub(super) ready: HashMap<UrlWidthKey, Arc<Path>>,
    pub(super) pending: HashMap<UrlWidthKey, bool>,
    pub(super) probed_miss: HashSet<UrlWidthKey>,
    pub(super) upgrade_fetch: HashSet<UrlWidthKey>,
    pub(super) failed: HashSet<UrlWidthKey>,
    pub(super) aspects: HashMap<SharedString, Option<f32>>,
    pub(super) tones: HashMap<SharedString, LogoTone>,
}

impl LogoCache {
    pub(super) fn clear_volatile(&mut self) {
        self.clear_memory();
        self.ready.shrink_to_fit();
        self.probed_miss.shrink_to_fit();
        self.failed.shrink_to_fit();
        self.aspects.shrink_to_fit();
        self.tones.shrink_to_fit();
    }

    pub(super) fn forget(&mut self, urls: &HashSet<String>) {
        let known = |url: &SharedString| urls.contains(url.as_ref());
        self.ready.retain(|k, _| !known(&k.url));
        self.probed_miss.retain(|k| !known(&k.url));
        self.failed.retain(|k| !known(&k.url));
        self.aspects.retain(|k, _| !known(k));
        self.tones.retain(|k, _| !known(k));
    }

    pub(super) fn retry_failed(&mut self) -> bool {
        self.probed_miss.clear();
        let had = !self.failed.is_empty();
        self.failed.clear();
        had
    }

    pub(super) fn clear_memory(&mut self) {
        self.ready.clear();
        self.probed_miss.clear();
        self.failed.clear();
        self.aspects.clear();
        self.tones.clear();
    }

    /// Zero-allocation cache-hit check; returns `Ok(art)` when no new job is
    /// needed, or `Err(key)` after recording the request as pending.
    pub(super) fn begin_request(
        &mut self,
        url: &str,
        width: u32,
        fetch: bool,
    ) -> Result<Art, UrlWidthKey> {
        let lookup = UrlKeyRef(url, width);
        let lookup_ref: &dyn UrlKeyLookup<_> = &lookup;
        if let Some(p) = self.ready.get(lookup_ref) {
            return Ok(Art::Ready(p.clone()));
        }
        if self.failed.contains(lookup_ref) {
            return Ok(Art::Missing);
        }
        if let Some((existing_key, &in_flight_fetch)) = self.pending.get_key_value(lookup_ref) {
            if fetch && !in_flight_fetch {
                self.upgrade_fetch.insert(existing_key.clone());
            }
            return Ok(Art::Loading);
        }
        if !fetch && self.probed_miss.contains(lookup_ref) {
            return Ok(Art::Loading);
        }
        if fetch {
            self.probed_miss.remove(lookup_ref);
        }
        let key = UrlWidthKey::new(SharedString::from(url.to_string()), width);
        self.pending.insert(key.clone(), fetch);
        Err(key)
    }

    pub(super) fn finish_miss(&mut self, key: &UrlWidthKey) -> bool {
        self.upgrade_fetch.remove(key) || {
            self.probed_miss.insert(key.clone());
            false
        }
    }
}

impl ArtStore {
    /// Resolve an alpha-trimmed game logo at `width` physical pixels off the UI thread.
    pub fn get_logo(
        &mut self,
        url: &str,
        width: u32,
        allow_fetch: bool,
        cx: &mut Context<Self>,
    ) -> Art {
        if url.is_empty() {
            return Art::Missing;
        }
        let width = bucket(width);
        let key = match self.logo.begin_request(url, width, allow_fetch) {
            Ok(art) => return art,
            Err(key) => key,
        };
        irori_services::art_cache::note_used(&digest(url));
        let scheduler = self.scheduler.clone();
        let job_id = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 0);
        let url_owned = key.url.to_string();
        let job = backend(cx).spawn(async move {
            let sched_dl = scheduler.clone();
            let res = logo_art::resolve_logo(&url_owned, width, allow_fetch, move || async move {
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
                store.logo.pending.remove(&key);
                let flush_now = store.pending.is_empty()
                    && store.cover_pending.is_empty()
                    && store.physical_pending.is_empty()
                    && store.logo.pending.is_empty();
                match result {
                    Ok(Some((path, aspect, tone))) => {
                        store.logo.upgrade_fetch.remove(&key);
                        store.logo.probed_miss.remove(&key);
                        store.record_logo_aspect(&key.url, aspect, cx);
                        store.logo.tones.insert(key.url.clone(), tone);
                        store.logo.ready.insert(key, path.into());
                        store.notify_batched(flush_now, cx);
                    }
                    Ok(None) => {
                        if store.logo.finish_miss(&key) {
                            drop(store.get_logo(&key.url, key.extra, true, cx));
                        }
                    }
                    Err(e) => {
                        store.logo.upgrade_fetch.remove(&key);
                        tracing::debug!("logo {}: {e:#}", key.url);
                        store.logo.failed.insert(key);
                        store.notify_batched(flush_now, cx);
                    }
                }
                burst.finish(cx);
            })
            .ok();
        })
        .detach();
        Art::Loading
    }

    /// Non-blocking lookup of a trimmed logo's `height / width` aspect ratio.
    pub fn logo_aspect(&self, url: &str) -> Option<f32> {
        if url.is_empty() {
            return None;
        }
        if let Some(known) = self.logo.aspects.get(url).copied() {
            return known;
        }
        self.aspects_by_digest.get(&logo_aspect_key(url)).copied()
    }

    /// Non-blocking lookup of a trimmed logo's dominant perceptual lightness.
    pub fn logo_tone(&self, url: &str) -> Option<LogoTone> {
        (!url.is_empty())
            .then(|| self.logo.tones.get(url).copied())
            .flatten()
    }

    fn record_logo_aspect(
        &mut self,
        url: &SharedString,
        aspect: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        self.logo.aspects.insert(url.clone(), aspect);
        if let Some(a) = aspect {
            let key = logo_aspect_key(url);
            let changed = self
                .aspects_by_digest
                .get(&key)
                .is_none_or(|prev| (*prev - a).abs() > 1e-4);
            if changed {
                self.aspects_by_digest.insert(key, a);
                self.schedule_aspect_save(cx);
            }
        }
    }
}
