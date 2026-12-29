//! Game art pipeline.
//!
//! Store art is often several megabytes per image. Decoding originals for a
//! grid of hundreds of tiles would cost gigabytes of RAM and seconds of CPU, so:
//!
//! 1. originals, thumbnails, cutouts, and pre-blurred ambient backdrops are
//!    probed, downloaded, and decoded strictly off the UI thread inside
//!    `irori_services::art_cache`;
//! 2. [`ArtStore`] holds only in-memory lookup maps, viewport scheduling
//!    (`ArtScheduler`), and batched GPUI notifications with zero synchronous
//!    filesystem I/O on the UI thread;
//! 3. views render thumbnail paths through an [`LruImageCache`], which bounds
//!    how many decoded images stay in GPU/CPU memory.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Global, Image, SharedString, Task,
    Window,
};
use irori_services::art_cache::paths::{BUCKETS, bucket, digest};
use irori_services::art_cache::pipeline;
pub use irori_services::art_cache::{Ambient, AmbientBlur, dominant_color};
pub use irori_services_media_tuning::logo_art::LogoTone;

/// Capacity threshold above which drained transient sets/maps release heap buffers.
const TRANSIENT_SHRINK_CAP: usize = 32;

macro_rules! clear_and_shrink {
    ($($col:expr),+ $(,)?) => {
        $($col.clear(); $col.shrink_to_fit();)+
    };
}

macro_rules! shrink_if_empty {
    ($($col:expr),+ $(,)?) => {
        $(if $col.is_empty() && $col.capacity() > crate::art::TRANSIENT_SHRINK_CAP { $col.shrink_to_fit(); })+
    };
}

mod cache;
mod priority;
pub use priority::prioritize_command;
mod cover;
mod logo;
mod notify;
mod physical;
mod scheduler;
use cache::BurstGuard;
pub use cache::{
    BIG_PICTURE_IMAGE_BUDGET_BYTES, DEFAULT_IMAGE_BUDGET_BYTES, GAME_PAGE_IMAGE_BUDGET_BYTES,
    GRID_IMAGE_BUDGET_BYTES, LruImageCache, STORES_IMAGE_BUDGET_BYTES, set_burst_drain_hook,
};
pub use cover::{cached_aspect, prefetch_cover};
pub(crate) use notify::notification_thumb;
pub use physical::{
    physical_art_for_game, physical_art_img, validate_and_trim_cutout,
    validate_manual_physical_source,
};
use scheduler::{ArtPriority, ArtScheduler, FailureTracker, JobCancelled, JobKey, Pending};

use crate::state::backend;

/// Concurrent art downloads.
const MAX_DOWNLOADS: usize = 16;
/// How long art counts as just arrived, for views that fade it in.
const FRESH_FOR: Duration = Duration::from_millis(500);
/// Minimum spacing between burst arrival notifications so dozens of
/// simultaneous thumbnails do not trigger dozens of full view redraws.
const NOTIFY_BATCH_WINDOW: Duration = Duration::from_millis(16);

/// Owned `(url, extra)` lookup key supporting zero-allocation `HashMap`/`HashSet`
/// probes from `(&str, extra)` via [`UrlKeyLookup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UrlKey<T> {
    pub(super) url: SharedString,
    pub(super) extra: T,
}

impl<T> UrlKey<T> {
    pub(super) fn new(url: SharedString, extra: T) -> Self {
        Self { url, extra }
    }
}

impl<T: Hash> Hash for UrlKey<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.url.as_ref().hash(state);
        self.extra.hash(state);
    }
}

pub(super) trait UrlKeyLookup<T> {
    fn parts(&self) -> (&str, &T);
}

impl<T: PartialEq> PartialEq for dyn UrlKeyLookup<T> + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.parts() == other.parts()
    }
}

impl<T: Eq> Eq for dyn UrlKeyLookup<T> + '_ {}

impl<T: Hash> Hash for dyn UrlKeyLookup<T> + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (url, extra) = self.parts();
        url.hash(state);
        extra.hash(state);
    }
}

impl<T> UrlKeyLookup<T> for UrlKey<T> {
    fn parts(&self) -> (&str, &T) {
        (self.url.as_ref(), &self.extra)
    }
}

impl<'a, T: 'a> std::borrow::Borrow<dyn UrlKeyLookup<T> + 'a> for UrlKey<T> {
    fn borrow(&self) -> &(dyn UrlKeyLookup<T> + 'a) {
        self
    }
}

pub(super) struct UrlKeyRef<'a, T>(pub(super) &'a str, pub(super) T);

impl<T> UrlKeyLookup<T> for UrlKeyRef<'_, T> {
    fn parts(&self) -> (&str, &T) {
        (self.0, &self.1)
    }
}

type ArtKey = UrlKey<(u32, bool)>;
type AmbientKey = UrlKey<AmbientBlur>;
type CoverKey = UrlKey<bool>;
type UrlWidthKey = UrlKey<u32>;

/// Availability of a piece of art.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Art {
    Ready(Arc<Path>),
    Loading,
    Missing,
}

#[derive(Default)]
pub struct ArtStore {
    ready: HashMap<ArtKey, Arc<Path>>,
    pending: HashMap<ArtKey, Pending>,
    failed: FailureTracker<ArtKey>,
    /// Pending thumbnails shown meanwhile at another width; they replace it without a fade.
    stood_in: HashSet<ArtKey>,
    cover_pending: HashMap<CoverKey, Pending>,
    cover_failed: FailureTracker<CoverKey>,
    cover_stood_in: HashSet<CoverKey>,
    physical_ready: HashMap<UrlWidthKey, Arc<Path>>,
    physical_pending: HashSet<UrlWidthKey>,
    physical_rejected: HashSet<UrlWidthKey>,
    logo: logo::LogoCache,
    /// When thumbnails freshly produced in this session became ready (art
    /// already on disk is not listed: it shows without a fade).
    arrived: HashMap<ArtKey, Instant>,
    /// Ambient art by URL and blur strength; `None` when it could not be produced.
    ambient: HashMap<AmbientKey, Option<Ambient>>,
    /// Height over width of art by URL, learnt from its thumbnail; `None`
    /// when it could not be read.
    aspects: HashMap<SharedString, Option<f32>>,
    /// Persisted aspect ratios indexed by 24-hex URL digest.
    aspects_by_digest: HashMap<String, f32>,
    aspects_save_task: Option<Task<()>>,
    aspect_pending: HashSet<SharedString>,
    /// URLs whose shape a view asked for; only theirs is read.
    aspect_wanted: HashSet<SharedString>,
    ambient_pending: HashSet<AmbientKey>,
    scheduler: ArtScheduler,
    render_gen: u64,
    in_render_pass: bool,
    last_notify: Option<Instant>,
    notify_scheduled: bool,
    notify_dirty: bool,
}

#[derive(Clone)]
struct ArtStoreHandle(Entity<ArtStore>);
impl Global for ArtStoreHandle {}

/// Warm the disk cache and in-memory thumbnail lookup for `url` at `width`
/// without mounting an image element or decoding into GPU/BGRA RAM yet.
pub fn prefetch_thumb(url: &str, width: u32, keep_alpha: bool, cx: &mut App) {
    if url.is_empty() || backend(cx).activity.busy() {
        return;
    }
    art_store(cx).update(cx, |s, cx| {
        drop(s.get_with_priority(url, width, keep_alpha, ArtPriority::Prefetch, cx));
    });
}

/// The blurred backdrop and colour of `url` at the standard blur radius,
/// starting their production when they are not cached in memory yet.
pub fn ambient(url: &str, cx: &mut App) -> Option<Ambient> {
    ambient_with_blur(url, AmbientBlur::Standard, cx)
}

/// Already-cached blurred backdrop of `url` in memory, without triggering any
/// download, disk read, or CPU blur encode.
pub fn ambient_cached(url: &str, cx: &App) -> Option<Ambient> {
    if url.is_empty() {
        return None;
    }
    let lookup = UrlKeyRef(url, AmbientBlur::Standard);
    art_store(cx)
        .read(cx)
        .ambient
        .get(&lookup as &dyn UrlKeyLookup<_>)
        .and_then(Clone::clone)
}

/// The blurred backdrop and colour of `url` at `blur`, starting their
/// production off the UI thread when not cached in memory yet.
pub fn ambient_with_blur(url: &str, blur: AmbientBlur, cx: &mut App) -> Option<Ambient> {
    art_store(cx).update(cx, |s, cx| s.ambient_with_blur(url, blur, cx))
}

/// Height over width of `url`'s picture once it is known (see
/// [`ArtStore::aspect`]).
pub fn aspect(url: &str, cx: &mut App) -> Option<f32> {
    art_store(cx).update(cx, |s, cx| s.aspect(url, cx))
}

/// The art store entity; observe it to re-render when art arrives.
pub fn art_store(cx: &App) -> Entity<ArtStore> {
    cx.global::<ArtStoreHandle>().0.clone()
}

/// The art store entity if [`install`] has run (returns `None` in minimal tests).
pub fn try_art_store(cx: &App) -> Option<Entity<ArtStore>> {
    cx.try_global::<ArtStoreHandle>().map(|h| h.0.clone())
}

/// Clear volatile in-memory maps in the global [`ArtStore`] (disk thumbnails
/// remain intact and reload asynchronously off the UI thread on reopen).
pub fn clear_art_store_cache(cx: &mut App) {
    if let Some(store) = cx.try_global::<ArtStoreHandle>().map(|h| h.0.clone()) {
        store.update(cx, |s, _| s.clear_volatile());
    }
    crate::animated_backdrop::clear_cache(cx);
}

pub(crate) fn install(cx: &mut App) {
    let store = cx.new(|_| ArtStore::default());
    if let Some(b) = crate::state::try_backend(cx) {
        let weak = store.downgrade();
        let job = b.spawn_blocking(irori_services::art_cache::aspects::load_aspects);
        cx.spawn(async move |cx| {
            if let Ok(loaded) = job.await
                && !loaded.is_empty()
            {
                weak.update(cx, |s, _| s.hydrate_aspects(loaded)).ok();
            }
        })
        .detach();
    }
    cx.set_global(ArtStoreHandle(store));
}

pub(super) async fn acquire_download(
    scheduler: &ArtScheduler,
    job_id: u64,
) -> anyhow::Result<scheduler::DownloadPermit> {
    scheduler
        .acquire(job_id)
        .await
        .ok_or_else(|| anyhow::Error::new(JobCancelled))
}

impl ArtStore {
    /// Drop volatile in-memory path, ambient, and aspect lookups so hiding to
    /// the tray frees their hash maps while keeping disk thumbnails intact.
    pub fn clear_volatile(&mut self) {
        clear_and_shrink!(
            self.ready,
            self.failed,
            self.stood_in,
            self.cover_failed,
            self.cover_stood_in,
            self.physical_ready,
            self.physical_rejected,
            self.arrived,
            self.ambient,
            self.aspects,
            self.aspect_wanted
        );
        self.logo.clear_volatile();
    }

    pub(super) fn shrink_transient(&mut self) {
        shrink_if_empty!(
            self.pending,
            self.stood_in,
            self.cover_pending,
            self.cover_stood_in,
            self.arrived,
            self.aspect_pending,
            self.ambient_pending
        );
    }

    /// Art for `url` at least `width` physical pixels wide. Probes disk and
    /// produces the thumbnail off the UI thread when not in RAM; observers are
    /// notified when it is ready. `keep_alpha` keeps transparency (logos) by
    /// storing PNG.
    pub fn get(&mut self, url: &str, width: u32, keep_alpha: bool, cx: &mut Context<Self>) -> Art {
        self.get_with_priority(url, width, keep_alpha, ArtPriority::Visible, cx)
    }

    pub(super) fn get_with_priority(
        &mut self,
        url: &str,
        width: u32,
        keep_alpha: bool,
        priority: ArtPriority,
        cx: &mut Context<Self>,
    ) -> Art {
        if url.is_empty() {
            return Art::Missing;
        }
        let width = bucket(width);
        let lookup = UrlKeyRef(url, (width, keep_alpha));
        let lookup_ref: &dyn UrlKeyLookup<_> = &lookup;
        if let Some(p) = self.ready.get(lookup_ref) {
            return Art::Ready(p.clone());
        }
        let now = Instant::now();
        if self.failed.is_blocked(lookup_ref, now) {
            return Art::Missing;
        }
        let render_gen = if priority == ArtPriority::Visible {
            self.begin_render_pass(cx)
        } else {
            self.render_gen
        };
        if let Some((existing, pending)) = self.pending.get_key_value(lookup_ref) {
            pending.touch(priority);
            let job_key = JobKey::Thumb {
                url: existing.url.clone(),
                width,
                alpha: keep_alpha,
            };
            self.scheduler.touch(&job_key, priority, render_gen);
            return self.stand_in_or_loading(url, width, keep_alpha, Some(existing.url.clone()));
        }
        let key = ArtKey::new(SharedString::from(url.to_string()), (width, keep_alpha));
        let job_key = JobKey::Thumb {
            url: key.url.clone(),
            width,
            alpha: keep_alpha,
        };
        irori_services::art_cache::note_used(&digest(url));
        let shown = self.stand_in_or_loading(url, width, keep_alpha, Some(key.url.clone()));
        let b = backend(cx);
        let scheduler = self.scheduler.clone();
        let Some(pending) = scheduler.schedule(job_key, priority, render_gen, &b.activity) else {
            return shown;
        };
        let job_id = pending.id;
        self.pending.insert(key.clone(), pending.clone());
        let url_owned = key.url.clone();
        let job = b.spawn(async move {
            let sched_dl = scheduler.clone();
            let res = pending
                .run(pipeline::resolve_thumb(
                    &url_owned,
                    width,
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
                if store.pending.get(&key).is_none_or(|job| job.id != job_id) {
                    burst.finish(cx);
                    return;
                }
                let pending = store.pending.remove(&key);
                let flush_now = store.pending.is_empty() && store.cover_pending.is_empty();
                let stood_in = store.stood_in.remove(&key);
                if pending.is_some_and(|job| job.discard(&result)) {
                    irori_core::activity_metrics::count(|m| &m.discarded);
                    store.notify_batched(flush_now, cx);
                    burst.finish(cx);
                    return;
                }
                match result {
                    Ok(done) => {
                        if !done.from_disk && !stood_in {
                            store.arrived.insert(key.clone(), Instant::now());
                        }
                        let path: Arc<Path> = done.path.into();
                        store.note_shown(&key.url, &path, cx);
                        store.ready.insert(key, path);
                    }
                    Err(e) => {
                        tracing::debug!("art {}: {e:#}", key.url);
                        store.failed.record_error(key, &e, Instant::now());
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

    /// Candidate GPUI keys for the focused game. Probe known size buckets
    /// rather than scanning all the files the catalog has ever displayed.
    fn retained_keys(&self, urls: &[&str]) -> HashSet<u64> {
        use gpui_kit::{Resource, hash};
        let mut keys = HashSet::new();
        let mut remember = |path: &Arc<Path>| {
            keys.insert(hash(&Resource::Path(path.clone())));
        };
        for url in urls {
            for width in BUCKETS {
                for alpha in [false, true] {
                    if let Some(p) = self
                        .ready
                        .get(&UrlKeyRef(url, (width, alpha)) as &dyn UrlKeyLookup<_>)
                    {
                        remember(p);
                    }
                }
                if let Some(p) = self
                    .physical_ready
                    .get(&UrlKeyRef(url, width) as &dyn UrlKeyLookup<_>)
                {
                    remember(p);
                }
            }
            for blur in [AmbientBlur::Standard, AmbientBlur::Soft, AmbientBlur::Sharp] {
                if let Some(Some(a)) = self
                    .ambient
                    .get(&UrlKeyRef(url, blur) as &dyn UrlKeyLookup<_>)
                {
                    remember(&a.backdrop);
                }
            }
        }
        keys
    }

    /// Find any already-ready thumbnail path for `url` in `self.ready`.
    fn ready_thumb(&self, url: &str) -> Option<Arc<Path>> {
        [false, true].into_iter().find_map(|alpha| {
            BUCKETS
                .iter()
                .find_map(|&w| {
                    self.ready
                        .get(&UrlKeyRef(url, (w, alpha)) as &dyn UrlKeyLookup<_>)
                })
                .cloned()
        })
    }

    /// Height over width of `url`'s picture, once one of its thumbnails is
    /// ready ([`Self::get`]) and its header was read; `None` until then or
    /// when it can't be. Asking starts the reading; observers are notified
    /// when the shape is learnt.
    pub fn aspect(&mut self, url: &str, cx: &mut Context<Self>) -> Option<f32> {
        if url.is_empty() {
            return None;
        }
        if let Some(known) = self.aspects.get(url) {
            return *known;
        }
        if let Some(&a) = self.aspects_by_digest.get(&digest(url)) {
            self.aspects
                .insert(SharedString::from(url.to_string()), Some(a));
            return Some(a);
        }
        let url_key = SharedString::from(url.to_string());
        if self.aspect_wanted.insert(url_key.clone())
            && let Some(thumb) = self.ready_thumb(url)
        {
            self.learn_aspect(&url_key, &thumb, cx);
        }
        None
    }

    /// A thumbnail of `url` is ready: read its shape if a view wants it.
    fn note_shown(&mut self, url: &SharedString, thumb: &Arc<Path>, cx: &mut Context<Self>) {
        if !self.aspects.contains_key(url) && self.aspect_wanted.contains(url) {
            self.learn_aspect(url, thumb, cx);
        }
    }

    /// Read the size of `thumb`, a thumbnail of `url`, off the UI thread,
    /// unless `url`'s shape is known or being read.
    fn learn_aspect(&mut self, url: &SharedString, thumb: &Arc<Path>, cx: &mut Context<Self>) {
        if self.aspects.contains_key(url) || !self.aspect_pending.insert(url.clone()) {
            return;
        }
        let path = thumb.clone();
        let job = backend(cx).spawn_blocking(move || pipeline::read_aspect(&path));
        let url = url.clone();
        cx.spawn(async move |this, cx| {
            let aspect = job.await.ok().flatten();
            this.update(cx, |store, cx| {
                store.aspect_pending.remove(&url);
                store.record_aspect(&url, aspect, cx);
                store.notify_batched(store.aspect_pending.is_empty(), cx);
            })
            .ok();
        })
        .detach();
    }

    /// While `key` is produced, the same art at the nearest width already in
    /// memory, so a tile that changes size keeps its picture instead of
    /// flashing a placeholder.
    fn stand_in_or_loading(
        &mut self,
        url: &str,
        target_width: u32,
        alpha: bool,
        owned_url: Option<SharedString>,
    ) -> Art {
        let at = |width: u32| {
            let lookup = UrlKeyRef(url, (width, alpha));
            self.ready.get(&lookup as &dyn UrlKeyLookup<_>)
        };
        let larger = BUCKETS
            .iter()
            .filter(|w| **w > target_width)
            .find_map(|w| at(*w));
        let stand_in = larger
            .or_else(|| {
                BUCKETS
                    .iter()
                    .rev()
                    .filter(|w| **w < target_width)
                    .find_map(|w| at(*w))
            })
            .cloned();
        match stand_in {
            Some(path) => {
                let lookup = UrlKeyRef(url, (target_width, alpha));
                if !self.stood_in.contains(&lookup as &dyn UrlKeyLookup<_>) {
                    let key_url = owned_url.unwrap_or_else(|| SharedString::from(url.to_string()));
                    self.stood_in
                        .insert(ArtKey::new(key_url, (target_width, alpha)));
                }
                Art::Ready(path)
            }
            None => Art::Loading,
        }
    }

    /// Whether the thumbnail for these arguments was produced moments ago, so
    /// a view can fade it in rather than have it pop.
    pub fn is_fresh(&mut self, url: &str, width: u32, keep_alpha: bool) -> bool {
        if self.arrived.is_empty() {
            return false;
        }
        let now = Instant::now();
        self.arrived
            .retain(|_, at| now.duration_since(*at) < FRESH_FOR);
        if self.arrived.is_empty() {
            shrink_if_empty!(self.arrived);
            return false;
        }
        let lookup = UrlKeyRef(url, (bucket(width), keep_alpha));
        self.arrived.contains_key(&lookup as &dyn UrlKeyLookup<_>)
    }

    /// The blurred backdrop and colour of `url` at the standard blur radius.
    pub fn ambient(&mut self, url: &str, cx: &mut Context<Self>) -> Option<Ambient> {
        self.ambient_with_blur(url, AmbientBlur::Standard, cx)
    }

    /// The blurred backdrop and colour of `url` at `blur`, or `None` while
    /// probed/produced off the UI thread (observers are notified) or on error.
    pub fn ambient_with_blur(
        &mut self,
        url: &str,
        blur: AmbientBlur,
        cx: &mut Context<Self>,
    ) -> Option<Ambient> {
        if url.is_empty() {
            return None;
        }
        let lookup = UrlKeyRef(url, blur);
        let lookup_ref: &dyn UrlKeyLookup<_> = &lookup;
        if let Some(known) = self.ambient.get(lookup_ref) {
            return known.clone();
        }
        if self.ambient_pending.contains(lookup_ref) {
            return None;
        }
        let key = AmbientKey::new(SharedString::from(url.to_string()), blur);
        irori_services::art_cache::note_used(&digest(url));
        self.ambient_pending.insert(key.clone());
        let scheduler = self.scheduler.clone();
        let job_id = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 0);
        let source = key.url.clone();
        let job = backend(cx).spawn(async move {
            let sched_dl = scheduler.clone();
            let res = irori_services::art_cache::ambient::resolve_ambient(
                &source,
                blur,
                move || async move { acquire_download(&sched_dl, job_id).await },
            )
            .await;
            scheduler.complete_without_download(job_id);
            res
        });
        let burst = BurstGuard::enter();
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            drop(this.update(cx, |store, cx| {
                store.ambient_pending.remove(&key);
                let flush_now = store.ambient_pending.is_empty();
                let ambient = result
                    .inspect_err(|e| tracing::debug!("ambient art {}: {e:#}", key.url))
                    .ok();
                store.ambient.insert(key, ambient);
                store.notify_batched(flush_now, cx);
                burst.finish(cx);
            }));
        })
        .detach();
        None
    }

    /// Drop what is kept of `urls`, in memory and on disk, so they are
    /// downloaded and cut again the next time they are shown.
    pub fn forget(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        let urls: HashSet<String> = urls.into_iter().filter(|u| !u.is_empty()).collect();
        if urls.is_empty() {
            return;
        }
        let url_list: Vec<String> = urls.iter().cloned().collect();
        crate::animated_backdrop::forget_urls(&url_list, cx);
        let job = backend(cx).spawn_blocking(move || {
            irori_services::art_cache::paths::forget_files(&url_list);
            irori_services_media_tuning::logo_art::forget_logo_files(&url_list);
        });
        cx.spawn(async move |this, cx| {
            if let Err(e) = job.await {
                tracing::debug!("forgetting cached art files failed: {e:#}");
            }
            drop(this.update(cx, |store, cx| {
                let known = |url: &SharedString| urls.contains(url.as_ref());
                store.ready.retain(|k, _| !known(&k.url));
                store.failed.retain(|k| !known(&k.url));
                store.cover_failed.retain(|k| !known(&k.url));
                store.cover_stood_in.retain(|k| !known(&k.url));
                store.physical_ready.retain(|k, _| !known(&k.url));
                store.physical_rejected.retain(|k| !known(&k.url));
                store.ambient.retain(|k, _| !known(&k.url));
                store.aspects.retain(|k, _| !known(k));
                store.logo.forget(&urls);
                for u in &urls {
                    store.aspects_by_digest.remove(&digest(u));
                    store
                        .aspects_by_digest
                        .remove(&irori_services_media_tuning::logo_art::logo_aspect_key(u));
                }
                cx.notify();
            }));
        })
        .detach();
    }

    /// Forget failures so they are retried (after connectivity returns).
    pub fn retry_failed(&mut self, cx: &mut Context<Self>) {
        let before = self.ambient.len();
        self.ambient.retain(|_, a| a.is_some());
        let logo_retried = self.logo.retry_failed();
        if !self.failed.is_empty()
            || !self.cover_failed.is_empty()
            || !self.physical_rejected.is_empty()
            || logo_retried
            || self.ambient.len() != before
        {
            self.failed.clear();
            self.cover_failed.clear();
            self.physical_rejected.clear();
            cx.notify();
        }
    }

    /// Drop every cached entry in memory after the on-disk art cache is
    /// cleared in Storage so subsequent renders re-download and cut art fresh.
    pub fn clear_memory_cache(&mut self, cx: &mut Context<Self>) {
        self.clear_volatile();
        clear_and_shrink!(self.aspects_by_digest);
        crate::animated_backdrop::clear_cache(cx);
        cx.notify();
    }

    /// Notify observers immediately when idle or at the end of a batch, and
    /// coalesce rapid intermediate arrivals within [`NOTIFY_BATCH_WINDOW`].
    fn notify_batched(&mut self, flush_now: bool, cx: &mut Context<Self>) {
        if flush_now {
            self.shrink_transient();
        }
        let now = Instant::now();
        let due_now = flush_now
            || self
                .last_notify
                .is_none_or(|last| now.duration_since(last) >= NOTIFY_BATCH_WINDOW);
        if due_now {
            self.notify_dirty = false;
            self.last_notify = Some(now);
            cx.notify();
            return;
        }
        self.notify_dirty = true;
        if self.notify_scheduled {
            return;
        }
        self.notify_scheduled = true;
        let delay = self
            .last_notify
            .map(|last| NOTIFY_BATCH_WINDOW.saturating_sub(now.duration_since(last)))
            .unwrap_or(NOTIFY_BATCH_WINDOW);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            drop(this.update(cx, |store, cx| {
                store.notify_scheduled = false;
                if store.notify_dirty {
                    store.notify_dirty = false;
                    store.last_notify = Some(Instant::now());
                    cx.notify();
                }
            }));
        })
        .detach();
    }
}

/// Evict an `ImageSource::Image` asset from both the GPU sprite atlas (when a
/// window is available) and GPUI's global `App::loading_assets` table.
pub fn drop_image_asset(image: Arc<Image>, window: Option<&mut Window>, cx: &mut App) {
    if let Some(window) = window
        && let Some(rendered) = image.clone().get_render_image(window, cx)
    {
        cx.drop_image(rendered, Some(window));
    }
    image.remove_asset(cx);
}

/// Evict an `ImageSource::Image` asset from a window handle's sprite atlas (if
/// still open) and from GPUI's global `App::loading_assets` table.
pub fn drop_image_asset_in(image: Arc<Image>, window: AnyWindowHandle, cx: &mut App) {
    drop(window.update(cx, |_, window, cx| {
        drop_image_asset(image.clone(), Some(window), cx);
    }));
    image.remove_asset(cx);
}

#[cfg(test)]
mod tests;
