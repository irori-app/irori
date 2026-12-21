//! Game art pipeline.
//!
//! Store art is often several megabytes per image. Decoding originals for a
//! grid of hundreds of tiles would cost gigabytes of RAM and seconds of CPU, so:
//!
//! 1. originals are downloaded once into the disk cache;
//! 2. a thumbnail is produced per width bucket (decode + resize once, on the
//!    blocking pool) and stored as JPEG/PNG next to it;
//! 3. views render the thumbnail path through an [`LruImageCache`], which
//!    bounds how many decoded images stay in GPU/CPU memory.
//!
//! The disk cache has a size cap (`iroriArtCacheLimit`), kept by
//! `irori_services::art_cache`; art asked for here is noted as in use, so the
//! cap never removes what is shown.
//!
//! Backdrop art also gets an [`Ambient`]: a small pre-blurred copy (a GPU blur
//! of a full-size image every frame would cost far more), the colour the art
//! is mostly made of, which tints the page around it, and the darkest and
//! lightest tones of the blurred copy, which let text over it be held legible
//! ([`crate::components::ArtBackdrop`]).
//!
//! Views that draw art in its own shape ask for its [`aspect`]: the header
//! of a thumbnail already made is read once, off the UI thread.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Global, Image, SharedString, Window,
};
use irori_core::Paths;
use tokio::sync::Semaphore;

mod cache;
mod cover;
mod notify;
mod physical;
use cache::BurstGuard;
pub use cache::{
    BIG_PICTURE_IMAGE_BUDGET_BYTES, DEFAULT_IMAGE_BUDGET_BYTES, GAME_PAGE_IMAGE_BUDGET_BYTES,
    GRID_IMAGE_BUDGET_BYTES, LruImageCache, STORES_IMAGE_BUDGET_BYTES, set_burst_drain_hook,
};
pub use cover::prefetch_cover;
use irori_services::art_cache::encode::{resize, try_passthrough};
pub(crate) use notify::{NOTIFICATION_FIT_SIZE, notification_thumb};
pub use physical::{
    physical_art_for_game, physical_art_img, validate_and_trim_cutout,
    validate_manual_physical_source,
};

use crate::state::backend;

/// Thumbnail widths in physical pixels. Requests round up to the next bucket so
/// small window resizes reuse files.
const BUCKETS: [u32; 10] = [160, 240, 320, 480, 720, 960, 1280, 1920, 2560, 3840];
/// Concurrent art downloads.
const MAX_DOWNLOADS: usize = 12;
/// Width of blurred backdrops in physical pixels.
const AMBIENT_WIDTH: u32 = 480;
/// Blur radius (Gaussian sigma) of backdrops at [`AMBIENT_WIDTH`] (`1.1` at
/// 480 px matches `2.2` at 960 px). Crisp soft-focus keeps game artwork clearly
/// recognizable behind translucent cards and surfaces while staying gentle
/// behind UI text.
const AMBIENT_BLUR: f32 = 1.1;
/// Softer blur radius (Gaussian sigma) at [`AMBIENT_WIDTH`] (`4.0` at 480 px
/// matches `8.0` at 960 px) for dense form views such as Game Settings.
const AMBIENT_BLUR_SOFT: f32 = 4.0;
/// How long art counts as just arrived, for views that fade it in.
const FRESH_FOR: Duration = Duration::from_millis(500);
/// Minimum spacing between burst arrival notifications so dozens of
/// simultaneous thumbnails do not trigger dozens of full view redraws.
const NOTIFY_BATCH_WINDOW: Duration = Duration::from_millis(16);
/// Concurrent decodes. A full-size store image decodes to tens of MiB, so this
/// bounds peak memory (results are cached on disk; this only paces first loads).
const MAX_DECODES: usize = 6;

static DECODES: once_cell::sync::Lazy<Arc<Semaphore>> =
    once_cell::sync::Lazy::new(|| Arc::new(Semaphore::new(MAX_DECODES)));

/// Per-digest in-flight locks so concurrent callers requesting the same URL
/// share a single network download and never race on the `.tmp` write.
static INFLIGHT_DOWNLOADS: once_cell::sync::Lazy<
    parking_lot::Mutex<HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>,
> = once_cell::sync::Lazy::new(Default::default);

fn inflight_lock(key: &str) -> Arc<tokio::sync::Mutex<()>> {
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ArtKey {
    url: SharedString,
    width: u32,
    /// PNG with transparency (logos) vs JPEG; both may exist for one URL.
    alpha: bool,
}

/// Availability of a piece of art.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Art {
    Ready(Arc<Path>),
    Loading,
    Missing,
}

/// Blur strength for pre-blurred ambient backdrops at [`AMBIENT_WIDTH`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AmbientBlur {
    /// Standard soft-focus (`1.1` sigma at 480 px) used by Game Page, Focus, and Library.
    #[default]
    Standard,
    /// Softer blur (`4.0` sigma at 480 px) behind dense form views such as Game Settings.
    Soft,
}

impl AmbientBlur {
    pub(crate) fn sigma(self) -> f32 {
        match self {
            AmbientBlur::Standard => AMBIENT_BLUR,
            AmbientBlur::Soft => AMBIENT_BLUR_SOFT,
        }
    }

    fn cache_suffix(self) -> &'static str {
        match self {
            AmbientBlur::Standard => "ambient8",
            AmbientBlur::Soft => "ambient10-soft",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct AmbientKey {
    url: SharedString,
    blur: AmbientBlur,
}

/// The blurred backdrop and dominant colour of one image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ambient {
    pub backdrop: Arc<Path>,
    /// sRGB colour the art is mostly made of: its most common vivid hue, or
    /// its average for art without one.
    pub rgb: [u8; 3],
    /// The darkest and the lightest pixel of the blurred copy (sRGB), the
    /// extremes anything drawn over the backdrop can meet.
    pub darkest: [u8; 3],
    pub lightest: [u8; 3],
}

pub struct ArtStore {
    ready: HashMap<ArtKey, Arc<Path>>,
    pending: HashSet<ArtKey>,
    failed: HashSet<ArtKey>,
    /// Pending thumbnails shown meanwhile at another width (see
    /// [`ArtStore::stand_in`]); they replace it without a fade.
    stood_in: HashSet<ArtKey>,
    cover_pending: HashSet<(SharedString, bool)>,
    cover_failed: HashSet<(SharedString, bool)>,
    cover_stood_in: HashSet<(SharedString, bool)>,
    physical_ready: HashMap<(SharedString, u32), Arc<Path>>,
    physical_pending: HashSet<(SharedString, u32)>,
    physical_rejected: HashSet<(SharedString, u32)>,
    /// When thumbnails produced in this session became ready (art already on
    /// disk is not listed: it shows at once and needs no fade).
    arrived: HashMap<ArtKey, Instant>,
    /// Ambient art by URL and blur strength; `None` when it could not be produced.
    ambient: HashMap<AmbientKey, Option<Ambient>>,
    /// Height over width of art by URL, learnt from its thumbnail; `None`
    /// when it could not be read.
    aspects: HashMap<SharedString, Option<f32>>,
    aspect_pending: HashSet<SharedString>,
    /// URLs whose shape a view asked for; only theirs is read.
    aspect_wanted: HashSet<SharedString>,
    /// The last thumbnail made ready per URL, to read a shape from.
    shown: HashMap<SharedString, Arc<Path>>,
    ambient_pending: HashSet<AmbientKey>,
    downloads: Arc<Semaphore>,
    last_notify: Option<Instant>,
    notify_scheduled: bool,
    notify_dirty: bool,
}

#[derive(Clone)]
struct ArtStoreHandle(Entity<ArtStore>);
impl Global for ArtStoreHandle {}

/// The blurred backdrop and colour of `url` at the standard blur radius,
/// starting their production when they are not on disk yet. `None` until they
/// are ready or if they fail.
pub fn ambient(url: &str, cx: &mut App) -> Option<Ambient> {
    ambient_with_blur(url, AmbientBlur::Standard, cx)
}

/// Already-cached blurred backdrop of `url` in memory, without triggering any
/// download, disk read, or CPU blur encode.
pub fn ambient_cached(url: &str, cx: &App) -> Option<Ambient> {
    if url.is_empty() {
        return None;
    }
    let key = AmbientKey {
        url: SharedString::from(url.to_string()),
        blur: AmbientBlur::Standard,
    };
    art_store(cx)
        .read(cx)
        .ambient
        .get(&key)
        .and_then(Clone::clone)
}

/// The blurred backdrop and colour of `url` at `blur`, starting their
/// production when they are not on disk yet. `None` until ready or on error.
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
pub(crate) fn try_art_store(cx: &App) -> Option<Entity<ArtStore>> {
    cx.try_global::<ArtStoreHandle>().map(|h| h.0.clone())
}

/// Clear volatile in-memory maps in the global [`ArtStore`] (disk thumbnails
/// remain intact and reload synchronously on reopen).
pub fn clear_art_store_cache(cx: &mut App) {
    if let Some(store) = cx.try_global::<ArtStoreHandle>().map(|h| h.0.clone()) {
        store.update(cx, |s, _| s.clear_volatile());
    }
}

pub(crate) fn install(cx: &mut App) {
    let store = cx.new(|_| ArtStore {
        ready: HashMap::new(),
        pending: HashSet::new(),
        failed: HashSet::new(),
        stood_in: HashSet::new(),
        cover_pending: HashSet::new(),
        cover_failed: HashSet::new(),
        cover_stood_in: HashSet::new(),
        physical_ready: HashMap::new(),
        physical_pending: HashSet::new(),
        physical_rejected: HashSet::new(),
        arrived: HashMap::new(),
        ambient: HashMap::new(),
        aspects: HashMap::new(),
        aspect_pending: HashSet::new(),
        aspect_wanted: HashSet::new(),
        shown: HashMap::new(),
        ambient_pending: HashSet::new(),
        downloads: Arc::new(Semaphore::new(MAX_DOWNLOADS)),
        last_notify: None,
        notify_scheduled: false,
        notify_dirty: false,
    });
    cx.set_global(ArtStoreHandle(store));
}

fn bucket(width: u32) -> u32 {
    BUCKETS
        .iter()
        .copied()
        .find(|b| *b >= width)
        .unwrap_or(*BUCKETS.last().unwrap_or(&3840))
}

fn digest(url: &str) -> String {
    irori_core::paths::art_digest(url)
}

fn thumb_path(url: &str, width: u32, alpha: bool) -> PathBuf {
    let ext = if alpha { "png" } else { "jpg" };
    Paths::get()
        .images_dir()
        .join("thumbs")
        .join(format!("{}-{width}.{ext}", digest(url)))
}

fn max_thumb_height(width: u32) -> u32 {
    width.saturating_mul(2)
}

fn ambient_paths(url: &str, blur: AmbientBlur) -> (PathBuf, PathBuf) {
    let dir = Paths::get().images_dir().join("thumbs");
    let name = format!("{}-{}", digest(url), blur.cache_suffix());
    (
        dir.join(format!("{name}.jpg")),
        dir.join(format!("{name}.rgb")),
    )
}

fn original_path(url: &str) -> PathBuf {
    Paths::get().art_original(url)
}

/// Every file the art store may keep for `url`.
fn cached_files(url: &str) -> Vec<PathBuf> {
    let (ambient, rgb) = ambient_paths(url, AmbientBlur::Standard);
    let (ambient_soft, rgb_soft) = ambient_paths(url, AmbientBlur::Soft);
    let legacy_dir = Paths::get().images_dir().join("thumbs");
    let legacy = format!("{}-ambient", digest(url));
    let legacy2 = format!("{}-ambient2", digest(url));
    let legacy3 = format!("{}-ambient3", digest(url));
    let legacy4 = format!("{}-ambient4", digest(url));
    let legacy5 = format!("{}-ambient5", digest(url));
    let legacy6 = format!("{}-ambient6", digest(url));
    let legacy6_soft = format!("{}-ambient6-soft", digest(url));
    let legacy7 = format!("{}-ambient7", digest(url));
    let legacy7_soft = format!("{}-ambient7-soft", digest(url));
    let legacy8_soft = format!("{}-ambient8-soft", digest(url));
    let legacy9_soft = format!("{}-ambient9-soft", digest(url));
    let mut files = vec![
        original_path(url),
        ambient,
        rgb,
        ambient_soft,
        rgb_soft,
        legacy_dir.join(format!("{legacy}.jpg")),
        legacy_dir.join(format!("{legacy}.rgb")),
        legacy_dir.join(format!("{legacy2}.jpg")),
        legacy_dir.join(format!("{legacy2}.rgb")),
        legacy_dir.join(format!("{legacy3}.jpg")),
        legacy_dir.join(format!("{legacy3}.rgb")),
        legacy_dir.join(format!("{legacy4}.jpg")),
        legacy_dir.join(format!("{legacy4}.rgb")),
        legacy_dir.join(format!("{legacy5}.jpg")),
        legacy_dir.join(format!("{legacy5}.rgb")),
        legacy_dir.join(format!("{legacy6}.jpg")),
        legacy_dir.join(format!("{legacy6}.rgb")),
        legacy_dir.join(format!("{legacy6_soft}.jpg")),
        legacy_dir.join(format!("{legacy6_soft}.rgb")),
        legacy_dir.join(format!("{legacy7}.jpg")),
        legacy_dir.join(format!("{legacy7}.rgb")),
        legacy_dir.join(format!("{legacy7_soft}.jpg")),
        legacy_dir.join(format!("{legacy7_soft}.rgb")),
        legacy_dir.join(format!("{legacy8_soft}.jpg")),
        legacy_dir.join(format!("{legacy8_soft}.rgb")),
        legacy_dir.join(format!("{legacy9_soft}.jpg")),
        legacy_dir.join(format!("{legacy9_soft}.rgb")),
    ];
    for width in BUCKETS {
        let thumb = thumb_path(url, width, false);
        if let Some(fitted) = notify::fitted_path(&thumb, NOTIFICATION_FIT_SIZE) {
            files.push(fitted);
        }
        files.push(thumb);
        files.push(thumb_path(url, width, true));
        files.push(physical::physical_thumb_path(url, width));
    }
    files
}

/// A local file referenced by a URL-ish string, if it is one.
fn local_path(url: &str) -> Option<PathBuf> {
    if let Some(p) = url.strip_prefix("file://") {
        return Some(PathBuf::from(p));
    }
    let path = Path::new(url);
    path.is_absolute().then(|| path.to_path_buf())
}

impl ArtStore {
    /// Drop volatile in-memory path, ambient, and aspect lookups so hiding to
    /// the tray frees their hash maps while keeping disk thumbnails intact.
    pub fn clear_volatile(&mut self) {
        self.ready.clear();
        self.ready.shrink_to_fit();
        self.failed.clear();
        self.failed.shrink_to_fit();
        self.stood_in.clear();
        self.stood_in.shrink_to_fit();
        self.cover_failed.clear();
        self.cover_failed.shrink_to_fit();
        self.cover_stood_in.clear();
        self.cover_stood_in.shrink_to_fit();
        self.physical_ready.clear();
        self.physical_ready.shrink_to_fit();
        self.physical_rejected.clear();
        self.physical_rejected.shrink_to_fit();
        self.arrived.clear();
        self.arrived.shrink_to_fit();
        self.ambient.clear();
        self.ambient.shrink_to_fit();
        self.aspects.clear();
        self.aspects.shrink_to_fit();
        self.aspect_wanted.clear();
        self.aspect_wanted.shrink_to_fit();
        self.shown.clear();
        self.shown.shrink_to_fit();
    }

    /// Art for `url` at least `width` physical pixels wide. Starts producing the
    /// thumbnail when missing; observers are notified when it is ready.
    /// `keep_alpha` keeps transparency (logos) by storing PNG.
    pub fn get(&mut self, url: &str, width: u32, keep_alpha: bool, cx: &mut Context<Self>) -> Art {
        if url.is_empty() {
            return Art::Missing;
        }
        let key = ArtKey {
            url: SharedString::from(url.to_string()),
            width: bucket(width),
            alpha: keep_alpha,
        };
        if let Some(p) = self.ready.get(&key) {
            return Art::Ready(p.clone());
        }
        if self.failed.contains(&key) {
            return Art::Missing;
        }
        if self.pending.contains(&key) {
            return self.stand_in_or_loading(&key);
        }
        // Shown from now on: the disk cache's trim keeps it.
        irori_services::art_cache::note_used(&digest(url));
        let thumb = thumb_path(url, key.width, keep_alpha);
        if thumb.is_file() {
            let p: Arc<Path> = thumb.into();
            self.note_shown(&key.url, &p, cx);
            self.ready.insert(key, p.clone());
            return Art::Ready(p);
        }
        self.pending.insert(key.clone());
        let shown = self.stand_in_or_loading(&key);
        let b = backend(cx);
        let permits = self.downloads.clone();
        let url = key.url.to_string();
        let width = key.width;
        let job = b.spawn(async move { produce(&url, width, keep_alpha, thumb, permits).await });
        let burst = BurstGuard::enter();
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |store, cx| {
                store.pending.remove(&key);
                let flush_now = store.pending.is_empty() && store.cover_pending.is_empty();
                let stood_in = store.stood_in.remove(&key);
                match result {
                    Ok(path) => {
                        if !stood_in {
                            store.arrived.insert(key.clone(), Instant::now());
                        }
                        let path: Arc<Path> = path.into();
                        store.note_shown(&key.url, &path, cx);
                        store.ready.insert(key, path);
                    }
                    Err(e) => {
                        tracing::debug!("art {}: {e:#}", key.url);
                        store.failed.insert(key);
                    }
                }
                store.notify_batched(flush_now, cx);
                burst.finish(cx);
            });
        })
        .detach();
        shown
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
        let url = SharedString::from(url.to_string());
        if self.aspect_wanted.insert(url.clone())
            && let Some(thumb) = self.shown.get(&url).cloned()
        {
            self.learn_aspect(&url, &thumb, cx);
        }
        None
    }

    /// A thumbnail of `url` is ready: read its shape if a view wants it.
    fn note_shown(&mut self, url: &SharedString, thumb: &Arc<Path>, cx: &mut Context<Self>) {
        self.shown.insert(url.clone(), thumb.clone());
        if self.aspect_wanted.contains(url) {
            self.learn_aspect(url, thumb, cx);
        }
    }

    /// Read the size of `thumb`, a thumbnail of `url`, off the UI thread,
    /// unless `url`'s shape is known or being read. Thumbnails keep their
    /// original's shape, and only the header is read.
    fn learn_aspect(&mut self, url: &SharedString, thumb: &Arc<Path>, cx: &mut Context<Self>) {
        if self.aspects.contains_key(url) || !self.aspect_pending.insert(url.clone()) {
            return;
        }
        let path = thumb.clone();
        let job = backend(cx).spawn_blocking(move || image::image_dimensions(&path).ok());
        let url = url.clone();
        cx.spawn(async move |this, cx| {
            let size = job.await.ok().flatten();
            let _ = this.update(cx, |store, cx| {
                store.aspect_pending.remove(&url);
                store
                    .aspects
                    .insert(url, size.and_then(|(w, h)| aspect_of(w, h)));
                store.notify_batched(store.aspect_pending.is_empty(), cx);
            });
        })
        .detach();
    }

    /// While `key` is produced, the same art at the nearest width already in
    /// memory, so a tile that changes size (interface size, a window crossing
    /// a bucket) keeps its picture instead of flashing a placeholder: the next
    /// larger width when there is one, else the largest smaller one.
    fn stand_in_or_loading(&mut self, key: &ArtKey) -> Art {
        let at = |width: u32| {
            self.ready.get(&ArtKey {
                width,
                ..key.clone()
            })
        };
        let larger = BUCKETS
            .iter()
            .filter(|w| **w > key.width)
            .find_map(|w| at(*w));
        let stand_in = larger
            .or_else(|| {
                BUCKETS
                    .iter()
                    .rev()
                    .filter(|w| **w < key.width)
                    .find_map(|w| at(*w))
            })
            .cloned();
        match stand_in {
            Some(path) => {
                self.stood_in.insert(key.clone());
                Art::Ready(path)
            }
            None => Art::Loading,
        }
    }

    /// Whether the thumbnail for these arguments was produced moments ago, so
    /// a view can fade it in rather than have it pop.
    pub fn is_fresh(&mut self, url: &str, width: u32, keep_alpha: bool) -> bool {
        let key = ArtKey {
            url: SharedString::from(url.to_string()),
            width: bucket(width),
            alpha: keep_alpha,
        };
        let now = Instant::now();
        self.arrived
            .retain(|_, at| now.duration_since(*at) < FRESH_FOR);
        self.arrived.contains_key(&key)
    }

    /// The blurred backdrop and colour of `url` at the standard blur radius.
    pub fn ambient(&mut self, url: &str, cx: &mut Context<Self>) -> Option<Ambient> {
        self.ambient_with_blur(url, AmbientBlur::Standard, cx)
    }

    /// The blurred backdrop and colour of `url` at `blur`, or `None` while
    /// they are produced (observers are notified) or when they cannot be.
    pub fn ambient_with_blur(
        &mut self,
        url: &str,
        blur: AmbientBlur,
        cx: &mut Context<Self>,
    ) -> Option<Ambient> {
        if url.is_empty() {
            return None;
        }
        let key = AmbientKey {
            url: SharedString::from(url.to_string()),
            blur,
        };
        if let Some(known) = self.ambient.get(&key) {
            return known.clone();
        }
        if self.ambient_pending.contains(&key) {
            return None;
        }
        irori_services::art_cache::note_used(&digest(url));
        let (image, rgb) = ambient_paths(url, blur);
        if let Some(found) = read_ambient(&image, &rgb) {
            self.ambient.insert(key, Some(found.clone()));
            return Some(found);
        }
        self.ambient_pending.insert(key.clone());
        let permits = self.downloads.clone();
        let source = key.url.to_string();
        let job = backend(cx)
            .spawn(async move { produce_ambient(&source, blur, image, rgb, permits).await });
        let burst = BurstGuard::enter();
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |store, cx| {
                store.ambient_pending.remove(&key);
                let flush_now = store.ambient_pending.is_empty();
                let ambient = result
                    .inspect_err(|e| tracing::debug!("ambient art {}: {e:#}", key.url))
                    .ok();
                store.ambient.insert(key, ambient);
                store.notify_batched(flush_now, cx);
                burst.finish(cx);
            });
        })
        .detach();
        None
    }

    /// Drop what is kept of `urls`, in memory and on disk, so they are
    /// downloaded and cut again the next time they are shown (art a store
    /// replaced under the same address, an edited local file).
    pub fn forget(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        let urls: HashSet<String> = urls.into_iter().filter(|u| !u.is_empty()).collect();
        if urls.is_empty() {
            return;
        }
        let files: Vec<PathBuf> = urls.iter().flat_map(|u| cached_files(u)).collect();
        let job = backend(cx).spawn_blocking(move || {
            for file in files {
                // Most sizes were never cut, so most files don't exist.
                let _ = std::fs::remove_file(file);
            }
        });
        cx.spawn(async move |this, cx| {
            let _ = job.await;
            let _ = this.update(cx, |store, cx| {
                let known = |url: &SharedString| urls.contains(url.as_ref());
                store.ready.retain(|k, _| !known(&k.url));
                store.failed.retain(|k| !known(&k.url));
                store.cover_failed.retain(|k| !known(&k.0));
                store.cover_stood_in.retain(|k| !known(&k.0));
                store.physical_ready.retain(|k, _| !known(&k.0));
                store.physical_rejected.retain(|k| !known(&k.0));
                store.ambient.retain(|k, _| !known(&k.url));
                store.aspects.retain(|k, _| !known(k));
                store.shown.retain(|k, _| !known(k));
                cx.notify();
            });
        })
        .detach();
    }

    /// Forget failures so they are retried (after connectivity returns).
    pub fn retry_failed(&mut self, cx: &mut Context<Self>) {
        let before = self.ambient.len();
        self.ambient.retain(|_, a| a.is_some());
        if !self.failed.is_empty()
            || !self.cover_failed.is_empty()
            || !self.physical_rejected.is_empty()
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
        self.ready.clear();
        self.failed.clear();
        self.stood_in.clear();
        self.cover_failed.clear();
        self.cover_stood_in.clear();
        self.physical_ready.clear();
        self.physical_rejected.clear();
        self.arrived.clear();
        self.ambient.clear();
        self.aspects.clear();
        self.shown.clear();
        cx.notify();
    }

    /// Notify observers immediately when idle or at the end of a batch, and
    /// coalesce rapid intermediate arrivals within [`NOTIFY_BATCH_WINDOW`].
    fn notify_batched(&mut self, flush_now: bool, cx: &mut Context<Self>) {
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
            let _ = this.update(cx, |store, cx| {
                store.notify_scheduled = false;
                if store.notify_dirty {
                    store.notify_dirty = false;
                    store.last_notify = Some(Instant::now());
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// Height over width of a `width` × `height` picture; `None` for an empty
/// one.
fn aspect_of(width: u32, height: u32) -> Option<f32> {
    (width > 0 && height > 0).then(|| height as f32 / width as f32)
}

/// The original of `url` on disk, downloading it on first use. A local
/// clip's original is its poster frame, so clips show like pictures
/// wherever a screenshot would (missing while the computer has no ffmpeg).
/// Acquires a download permit only for network fetches and drops it as soon as
/// the response is written, before any decode or resize begins.
async fn original(url: &str, downloads: &Arc<Semaphore>) -> Result<PathBuf> {
    if let Some(p) = local_path(url) {
        if irori_services::screenshots::is_video(&p) {
            return irori_services::media::posters::poster(&p).await;
        }
        return Ok(p);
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
    let _permit = downloads.clone().acquire_owned().await.ok();
    let fetch_url = cover::download_url(url);
    let bytes = irori_core::http::client()
        .get(fetch_url.as_ref())
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let write_path = orig.clone();
    irori_core::task::spawn_blocking(move || {
        irori_core::json_store::write_bytes(&write_path, &bytes)
    })
    .await??;
    Ok(orig)
}

/// Return the smallest already-cached thumbnail in `thumbs_dir` wider than
/// `width` with matching alpha format (e.g. `1280.jpg` when producing `960.jpg`),
/// so downscaling avoids decoding a multi-megabyte full-resolution original.
fn larger_cached_thumb(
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

/// Download (or read) the original and write a resized thumbnail, preferring
/// to downsample from an already-cached larger thumbnail when present and
/// bypassing full pixel decode/re-encode when the source already matches the
/// target format and fits within `width`.
async fn produce(
    url: &str,
    width: u32,
    keep_alpha: bool,
    thumb: PathBuf,
    downloads: Arc<Semaphore>,
) -> Result<PathBuf> {
    let key_digest = digest(url);
    if let Some(thumbs_dir) = thumb.parent().map(Path::to_path_buf) {
        let bigger = irori_core::task::spawn_blocking(move || {
            larger_cached_thumb(&thumbs_dir, &key_digest, width, keep_alpha)
        })
        .await
        .ok()
        .flatten();
        if let Some(bigger_src) = bigger {
            let _decode = DECODES.clone().acquire_owned().await?;
            let out = thumb.clone();
            let resized = irori_core::task::spawn_blocking(move || {
                resize(&bigger_src, width, keep_alpha, &out).map(|_| out)
            })
            .await?;
            if let Ok(done) = resized {
                return Ok(done);
            }
        }
    }
    let source = original(url, &downloads).await?;
    produce_from_source(source, width, keep_alpha, thumb).await
}

async fn produce_from_source(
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

/// Download (or read) the original and write its blurred backdrop and colour.
async fn produce_ambient(
    url: &str,
    blur: AmbientBlur,
    image: PathBuf,
    rgb: PathBuf,
    downloads: Arc<Semaphore>,
) -> Result<Ambient> {
    let source = original(url, &downloads).await?;
    let _decode = DECODES.clone().acquire_owned().await?;
    irori_core::task::spawn_blocking(move || write_ambient(&source, blur, &image, &rgb)).await?
}

fn write_ambient(
    source: &Path,
    blur: AmbientBlur,
    image: &Path,
    rgb_path: &Path,
) -> Result<Ambient> {
    let img = image::ImageReader::open(source)?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("decoding {}", source.display()))?;
    // `thumbnail` downscales in a single pass directly into the small target
    // buffer without allocating an intermediate `src_width * dst_height` image.
    let small = img
        .thumbnail(AMBIENT_WIDTH, max_thumb_height(AMBIENT_WIDTH))
        .into_rgb8();
    drop(img);
    let rgb = dominant_color(&image::imageops::thumbnail(&small, 64, 64));
    let blurred = image::imageops::fast_blur(&small, blur.sigma());
    let (darkest, lightest) = tonal_range(&blurred);
    if let Some(dir) = image.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = image.with_extension("tmp");
    {
        let file = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        image::codecs::jpeg::JpegEncoder::new_with_quality(file, 80).encode_image(&blurred)?;
    }
    std::fs::rename(&tmp, image)?;
    std::fs::write(rgb_path, hex::encode([rgb, darkest, lightest].concat()))?;
    Ok(Ambient {
        backdrop: image.into(),
        rgb,
        darkest,
        lightest,
    })
}

/// Reads what [`write_ambient`] wrote. Files from before the tonal range was
/// recorded hold only the colour; they read as missing, so they are made again.
fn read_ambient(image: &Path, rgb: &Path) -> Option<Ambient> {
    if !image.is_file() {
        return None;
    }
    let bytes = hex::decode(std::fs::read_to_string(rgb).ok()?.trim()).ok()?;
    let [r, g, b, dr, dg, db, lr, lg, lb]: [u8; 9] = bytes.try_into().ok()?;
    Some(Ambient {
        backdrop: image.into(),
        rgb: [r, g, b],
        darkest: [dr, dg, db],
        lightest: [lr, lg, lb],
    })
}

/// The pixels of least and greatest luminance.
fn tonal_range(img: &image::RgbImage) -> ([u8; 3], [u8; 3]) {
    let luma = |p: &[u8; 3]| 2126 * p[0] as u32 + 7152 * p[1] as u32 + 722 * p[2] as u32;
    let mut pixels = img.pixels().map(|p| p.0);
    let Some(first) = pixels.next() else {
        return ([0; 3], [255; 3]);
    };
    pixels.fold((first, first), |(dark, light), p| {
        (
            if luma(&p) < luma(&dark) { p } else { dark },
            if luma(&p) > luma(&light) { p } else { light },
        )
    })
}

/// The colour an image is mostly made of. Pixels vote for one of 24 hue
/// bins, weighted by how vivid they are (near-grey, near-black and
/// near-white pixels barely count); the winning bin's average is the answer.
/// Images with no vivid colour at all get their plain average.
pub fn dominant_color(img: &image::RgbImage) -> [u8; 3] {
    const BINS: usize = 24;
    let mut bins = [[0f64; 4]; BINS];
    let mut total = [0f64; 3];
    for p in img.pixels() {
        let [r, g, b] = p.0.map(|c| c as f64 / 255.0);
        total[0] += r;
        total[1] += g;
        total[2] += b;
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let chroma = max - min;
        if chroma < 0.08 || max < 0.15 {
            continue;
        }
        let hue = if max == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if max == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        } / 6.0;
        // Vivid, mid-bright pixels weigh most; pale highlights least.
        let weight = chroma * (1.0 - (max - 0.6).abs());
        let bin = &mut bins[((hue * BINS as f64) as usize).min(BINS - 1)];
        bin[0] += r * weight;
        bin[1] += g * weight;
        bin[2] += b * weight;
        bin[3] += weight;
    }
    let to_u8 = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let best = bins.iter().max_by(|a, b| a[3].total_cmp(&b[3]));
    match best {
        Some(bin) if bin[3] > img.pixels().len() as f64 * 0.01 => {
            [bin[0], bin[1], bin[2]].map(|c| to_u8(c / bin[3]))
        }
        _ => {
            let n = img.pixels().len().max(1) as f64;
            total.map(|c| to_u8(c / n))
        }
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
    let _ = window.update(cx, |_, window, cx| {
        drop_image_asset(image.clone(), Some(window), cx);
    });
    image.remove_asset(cx);
}

#[cfg(test)]
mod tests;
