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

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, ImageCache, ImageCacheError, ImageCacheItem,
    RenderImage, Resource, SharedString, Window, hash,
};
use irori_core::Paths;
use tokio::sync::Semaphore;

use crate::state::backend;

/// Thumbnail widths in physical pixels. Requests round up to the next bucket so
/// small window resizes reuse files.
const BUCKETS: [u32; 7] = [160, 240, 320, 480, 720, 1280, 1920];
/// Concurrent art downloads.
const MAX_DOWNLOADS: usize = 12;
/// Width of blurred backdrops in physical pixels. Blurred art has no detail
/// to lose, so a small image scaled up looks the same as a large one.
const AMBIENT_WIDTH: u32 = 640;
/// Blur radius (Gaussian sigma) of backdrops at [`AMBIENT_WIDTH`].
/// High sigma turns game art into an atmospheric colour wash without
/// competing with foreground cover edges or text.
const AMBIENT_BLUR: f32 = 36.0;
/// How long art counts as just arrived, for views that fade it in.
const FRESH_FOR: Duration = Duration::from_millis(500);
/// Minimum spacing between burst arrival notifications so dozens of
/// simultaneous thumbnails do not trigger dozens of full view redraws.
const NOTIFY_BATCH_WINDOW: Duration = Duration::from_millis(24);
/// Maximum file size eligible for zero-decode thumbnail passthrough.
const MAX_PASSTHROUGH_BYTES: u64 = 512 * 1024;
/// Concurrent decodes. A full-size store image decodes to tens of MiB, so this
/// bounds peak memory (results are cached on disk; this only paces first loads).
const MAX_DECODES: usize = 2;

static DECODES: once_cell::sync::Lazy<Arc<Semaphore>> =
    once_cell::sync::Lazy::new(|| Arc::new(Semaphore::new(MAX_DECODES)));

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
    /// When thumbnails produced in this session became ready (art already on
    /// disk is not listed: it shows at once and needs no fade).
    arrived: HashMap<ArtKey, Instant>,
    /// Ambient art by URL; `None` when it could not be produced.
    ambient: HashMap<SharedString, Option<Ambient>>,
    /// Height over width of art by URL, learnt from its thumbnail; `None`
    /// when it could not be read.
    aspects: HashMap<SharedString, Option<f32>>,
    aspect_pending: HashSet<SharedString>,
    /// URLs whose shape a view asked for; only theirs is read.
    aspect_wanted: HashSet<SharedString>,
    /// The last thumbnail made ready per URL, to read a shape from.
    shown: HashMap<SharedString, Arc<Path>>,
    ambient_pending: HashSet<SharedString>,
    downloads: Arc<Semaphore>,
    last_notify: Option<Instant>,
    notify_scheduled: bool,
    notify_dirty: bool,
}

#[derive(Clone)]
struct ArtStoreHandle(Entity<ArtStore>);
impl Global for ArtStoreHandle {}

/// The blurred backdrop and colour of `url`, starting their production when
/// they are not on disk yet. `None` until they are ready or if they fail.
pub fn ambient(url: &str, cx: &mut App) -> Option<Ambient> {
    art_store(cx).update(cx, |s, cx| s.ambient(url, cx))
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

pub(crate) fn install(cx: &mut App) {
    let store = cx.new(|_| ArtStore {
        ready: HashMap::new(),
        pending: HashSet::new(),
        failed: HashSet::new(),
        stood_in: HashSet::new(),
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
        .unwrap_or(*BUCKETS.last().unwrap_or(&1920))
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

fn ambient_paths(url: &str) -> (PathBuf, PathBuf) {
    let dir = Paths::get().images_dir().join("thumbs");
    let name = format!("{}-ambient2", digest(url));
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
    let (ambient, rgb) = ambient_paths(url);
    let legacy_dir = Paths::get().images_dir().join("thumbs");
    let legacy = format!("{}-ambient", digest(url));
    let mut files = vec![
        original_path(url),
        ambient,
        rgb,
        legacy_dir.join(format!("{legacy}.jpg")),
        legacy_dir.join(format!("{legacy}.rgb")),
    ];
    for width in BUCKETS {
        files.push(thumb_path(url, width, false));
        files.push(thumb_path(url, width, true));
    }
    files
}

/// A local file referenced by a URL-ish string, if it is one.
fn local_path(url: &str) -> Option<PathBuf> {
    if let Some(p) = url.strip_prefix("file://") {
        return Some(PathBuf::from(p));
    }
    url.starts_with('/').then(|| PathBuf::from(url))
}

impl ArtStore {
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
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |store, cx| {
                store.pending.remove(&key);
                let flush_now = store.pending.is_empty();
                if flush_now {
                    release_freed_memory(cx);
                }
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

    /// The blurred backdrop and colour of `url`, or `None` while they are
    /// produced (observers are notified) or when they cannot be.
    pub fn ambient(&mut self, url: &str, cx: &mut Context<Self>) -> Option<Ambient> {
        if url.is_empty() {
            return None;
        }
        let key = SharedString::from(url.to_string());
        if let Some(known) = self.ambient.get(&key) {
            return known.clone();
        }
        if self.ambient_pending.contains(&key) {
            return None;
        }
        irori_services::art_cache::note_used(&digest(url));
        let (image, rgb) = ambient_paths(url);
        if let Some(found) = read_ambient(&image, &rgb) {
            self.ambient.insert(key, Some(found.clone()));
            return Some(found);
        }
        self.ambient_pending.insert(key.clone());
        let permits = self.downloads.clone();
        let source = key.to_string();
        let job =
            backend(cx).spawn(async move { produce_ambient(&source, image, rgb, permits).await });
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update(cx, |store, cx| {
                store.ambient_pending.remove(&key);
                let ambient = result
                    .inspect_err(|e| tracing::debug!("ambient art {key}: {e:#}"))
                    .ok();
                store.ambient.insert(key, ambient);
                store.notify_batched(store.ambient_pending.is_empty(), cx);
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
                store.ambient.retain(|k, _| !known(k));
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
        if !self.failed.is_empty() || self.ambient.len() != before {
            self.failed.clear();
            cx.notify();
        }
    }

    /// Drop every cached entry in memory after the on-disk art cache is
    /// cleared in Storage so subsequent renders re-download and cut art fresh.
    pub fn clear_memory_cache(&mut self, cx: &mut Context<Self>) {
        self.ready.clear();
        self.failed.clear();
        self.stood_in.clear();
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

/// Hand memory freed by a batch of decodes back to the system. glibc keeps
/// it otherwise; `malloc_trim` walks every arena, so run it off the UI thread.
fn release_freed_memory(cx: &App) {
    backend(cx).spawn_blocking(|| {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        // SAFETY: malloc_trim only releases free pages; it is thread-safe.
        unsafe {
            libc::malloc_trim(0);
        }
    });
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
    if orig.is_file() {
        return Ok(orig);
    }
    let _permit = downloads.clone().acquire_owned().await.ok();
    if !orig.is_file() {
        let bytes = irori_core::http::client()
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        irori_core::json_store::write_bytes(&orig, &bytes)?;
    }
    Ok(orig)
}

/// Download (or read) the original and write a resized thumbnail, bypassing
/// full pixel decode/re-encode when the source already matches the target
/// format and fits within `width`.
async fn produce(
    url: &str,
    width: u32,
    keep_alpha: bool,
    thumb: PathBuf,
    downloads: Arc<Semaphore>,
) -> Result<PathBuf> {
    let source = original(url, &downloads).await?;
    let passthrough_src = source.clone();
    let passthrough_out = thumb.clone();
    let reused = tokio::task::spawn_blocking(move || {
        try_passthrough(&passthrough_src, width, keep_alpha, &passthrough_out)
    })
    .await??;
    if reused {
        return Ok(thumb);
    }
    let _decode = DECODES.clone().acquire_owned().await?;
    tokio::task::spawn_blocking(move || resize(&source, width, keep_alpha, &thumb).map(|_| thumb))
        .await?
}

/// Download (or read) the original and write its blurred backdrop and colour.
async fn produce_ambient(
    url: &str,
    image: PathBuf,
    rgb: PathBuf,
    downloads: Arc<Semaphore>,
) -> Result<Ambient> {
    let source = original(url, &downloads).await?;
    let _decode = DECODES.clone().acquire_owned().await?;
    tokio::task::spawn_blocking(move || write_ambient(&source, &image, &rgb)).await?
}

/// Fast path for thumbnails that already match the target format and width:
/// checks only the file size and image header (no pixel decode), then
/// atomically copies `source` to `out`.
fn try_passthrough(source: &Path, width: u32, keep_alpha: bool, out: &Path) -> Result<bool> {
    let Ok(meta) = std::fs::metadata(source) else {
        return Ok(false);
    };
    if meta.len() == 0 || meta.len() > MAX_PASSTHROUGH_BYTES {
        return Ok(false);
    }
    let Ok(reader) = image::ImageReader::open(source) else {
        return Ok(false);
    };
    let Ok(reader) = reader.with_guessed_format() else {
        return Ok(false);
    };
    let expected = if keep_alpha {
        image::ImageFormat::Png
    } else {
        image::ImageFormat::Jpeg
    };
    if reader.format() != Some(expected) {
        return Ok(false);
    }
    let Ok((src_w, src_h)) = reader.into_dimensions() else {
        return Ok(false);
    };
    if src_w == 0 || src_h == 0 || src_w > width {
        return Ok(false);
    }
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = out.with_extension("tmp");
    std::fs::copy(source, &tmp)?;
    std::fs::rename(&tmp, out)?;
    Ok(true)
}

fn write_ambient(source: &Path, image: &Path, rgb_path: &Path) -> Result<Ambient> {
    let img = image::ImageReader::open(source)?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("decoding {}", source.display()))?;
    let small = img
        .resize(
            AMBIENT_WIDTH,
            u32::MAX,
            image::imageops::FilterType::Triangle,
        )
        .to_rgb8();
    let rgb = dominant_color(&image::imageops::thumbnail(&small, 64, 64));
    let blurred = image::imageops::fast_blur(&small, AMBIENT_BLUR);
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

fn resize(source: &Path, width: u32, keep_alpha: bool, out: &Path) -> Result<()> {
    let img = image::ImageReader::open(source)?
        .with_guessed_format()?
        .decode()
        .with_context(|| format!("decoding {}", source.display()))?;
    let img = if img.width() > width {
        img.resize(width, u32::MAX, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = out.with_extension("tmp");
    if keep_alpha {
        img.save_with_format(&tmp, image::ImageFormat::Png)?;
    } else {
        let rgb = img.to_rgb8();
        let file = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(file, 86);
        enc.encode_image(&rgb)?;
    }
    std::fs::rename(&tmp, out)?;
    Ok(())
}

/// Image cache that keeps at most `capacity` decoded images, evicting the
/// least recently used. Attach with `div().image_cache(cache.clone())`.
pub struct LruImageCache {
    items: HashMap<u64, ImageCacheItem>,
    order: VecDeque<u64>,
    capacity: usize,
}

impl LruImageCache {
    pub fn new(capacity: usize, cx: &mut App) -> Entity<Self> {
        let entity = cx.new(|_| Self {
            items: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(8),
        });
        cx.observe_release(&entity, |cache, cx| {
            for (_, item) in cache.items.drain() {
                if let Some(Ok(image)) = item.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        entity
    }

    /// Keep at most `capacity` decoded images from now on, dropping the least
    /// recently used ones that no longer fit.
    pub fn set_capacity(&mut self, capacity: usize, cx: &mut App) {
        self.capacity = capacity.max(8);
        while self.items.len() > self.capacity {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(item) = self.items.remove(&old)
                && let Some(Ok(image)) = item.get()
            {
                cx.drop_image(image, None);
            }
        }
    }

    fn touch(&mut self, key: u64) {
        if let Some(pos) = self.order.iter().rposition(|k| *k == key) {
            if pos + 1 == self.order.len() {
                return;
            }
            self.order.remove(pos);
        }
        self.order.push_back(key);
    }
}

impl ImageCache for LruImageCache {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let key = hash(resource);
        if !self.items.contains_key(&key) {
            while self.items.len() >= self.capacity {
                let Some(old) = self.order.pop_front() else {
                    break;
                };
                if let Some(item) = self.items.remove(&old)
                    && let Some(Ok(image)) = item.get()
                {
                    cx.drop_image(image, Some(window));
                }
            }
            self.items.insert(key, ImageCacheItem::new(resource, cx));
        }
        self.touch(key);
        self.items.get(&key).and_then(|item| item.use_image(window))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dominant_color_prefers_the_vivid_majority() {
        // Mostly dark grey with a large orange area and a small blue one.
        let img = image::RgbImage::from_fn(64, 64, |x, y| {
            if y < 24 {
                image::Rgb([230, 110, 40])
            } else if x < 8 && y > 56 {
                image::Rgb([30, 80, 220])
            } else {
                image::Rgb([40, 40, 40])
            }
        });
        let [r, g, b] = dominant_color(&img);
        assert!(r > 200 && (90..130).contains(&g) && b < 60, "{r} {g} {b}");
    }

    #[test]
    fn dominant_color_of_grey_art_is_its_average() {
        let img = image::RgbImage::from_pixel(8, 8, image::Rgb([90, 90, 90]));
        assert_eq!(dominant_color(&img), [90, 90, 90]);
    }

    #[test]
    fn ambient_round_trips_through_disk() {
        let dir = std::env::temp_dir().join(format!("irori-ambient-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.png");
        image::RgbImage::from_pixel(1000, 500, image::Rgb([200, 60, 30]))
            .save(&src)
            .unwrap();
        let (image, rgb) = (dir.join("a.jpg"), dir.join("a.rgb"));
        let made = write_ambient(&src, &image, &rgb).unwrap();
        assert_eq!(made.rgb, [200, 60, 30]);
        // JPEG may shift a flat colour by a step or two.
        for tone in [made.darkest, made.lightest] {
            assert!(
                tone.iter()
                    .zip([200, 60, 30])
                    .all(|(a, b)| a.abs_diff(b) < 8)
            );
        }
        assert_eq!(image::open(&image).unwrap().width(), AMBIENT_WIDTH);
        assert_eq!(read_ambient(&image, &rgb), Some(made));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ambient_written_before_the_tonal_range_is_made_again() {
        let dir = std::env::temp_dir().join(format!("irori-ambient-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (image, rgb) = (dir.join("a.jpg"), dir.join("a.rgb"));
        std::fs::write(&image, b"jpeg").unwrap();
        std::fs::write(&rgb, "c83c1e").unwrap();
        assert_eq!(read_ambient(&image, &rgb), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tonal_range_finds_the_extremes() {
        let img = image::RgbImage::from_fn(4, 4, |x, y| match (x, y) {
            (0, 0) => image::Rgb([250, 250, 240]),
            (3, 3) => image::Rgb([5, 10, 0]),
            _ => image::Rgb([90, 120, 60]),
        });
        assert_eq!(tonal_range(&img), ([5, 10, 0], [250, 250, 240]));
    }

    #[test]
    fn aspects_are_height_over_width() {
        assert_eq!(aspect_of(600, 900), Some(1.5));
        assert_eq!(aspect_of(920, 430), Some(430.0 / 920.0));
        assert_eq!(aspect_of(0, 900), None);
    }

    #[test]
    fn buckets_round_up() {
        assert_eq!(bucket(1), 160);
        assert_eq!(bucket(161), 240);
        assert_eq!(bucket(5000), 1920);
    }

    #[test]
    fn resizes_and_keeps_alpha() {
        let dir = std::env::temp_dir().join(format!("irori-art-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.png");
        image::RgbaImage::from_pixel(800, 400, image::Rgba([255, 0, 0, 128]))
            .save(&src)
            .unwrap();
        let out = dir.join("out.png");
        resize(&src, 200, true, &out).unwrap();
        let img = image::open(&out).unwrap();
        assert_eq!((img.width(), img.height()), (200, 100));
        assert!(img.color().has_alpha());
        let jpg = dir.join("out.jpg");
        resize(&src, 200, false, &jpg).unwrap();
        assert!(!image::open(&jpg).unwrap().color().has_alpha());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resizes_gif_thumbnails() {
        let dir = std::env::temp_dir().join(format!("irori-art-gif-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("sample.gif");
        image::RgbaImage::from_pixel(320, 160, image::Rgba([20, 180, 90, 255]))
            .save_with_format(&src, image::ImageFormat::Gif)
            .unwrap();
        let out = dir.join("thumb.jpg");
        resize(&src, 160, false, &out).unwrap();
        let img = image::open(&out).unwrap();
        assert_eq!((img.width(), img.height()), (160, 80));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn passthrough_copies_matching_small_jpeg_and_rejects_oversized_or_other_formats() {
        let dir = std::env::temp_dir().join(format!("irori-art-pass-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let src_jpg = dir.join("header.jpg");
        image::RgbImage::from_pixel(460, 215, image::Rgb([40, 120, 210]))
            .save_with_format(&src_jpg, image::ImageFormat::Jpeg)
            .unwrap();

        // Already JPEG and 460 <= 480: copied verbatim without decode/re-encode.
        let out_480 = dir.join("out-480.jpg");
        assert!(try_passthrough(&src_jpg, 480, false, &out_480).unwrap());
        assert_eq!(
            std::fs::read(&src_jpg).unwrap(),
            std::fs::read(&out_480).unwrap()
        );

        // Wider than target bucket: must fall through to resize.
        let out_320 = dir.join("out-320.jpg");
        assert!(!try_passthrough(&src_jpg, 320, false, &out_320).unwrap());
        assert!(!out_320.exists());

        // Format mismatch (JPEG requested as keep_alpha PNG): must fall through.
        let out_png = dir.join("out-480.png");
        assert!(!try_passthrough(&src_jpg, 480, true, &out_png).unwrap());
        assert!(!out_png.exists());

        // PNG requested as JPEG (!keep_alpha): must fall through.
        let src_png = dir.join("logo.png");
        image::RgbaImage::from_pixel(200, 100, image::Rgba([255, 255, 255, 128]))
            .save_with_format(&src_png, image::ImageFormat::Png)
            .unwrap();
        let out_from_png = dir.join("from-png.jpg");
        assert!(!try_passthrough(&src_png, 480, false, &out_from_png).unwrap());
        // Same PNG with keep_alpha=true passes through cleanly.
        let out_keep_alpha = dir.join("keep-alpha.png");
        assert!(try_passthrough(&src_png, 480, true, &out_keep_alpha).unwrap());
        assert_eq!(
            std::fs::read(&src_png).unwrap(),
            std::fs::read(&out_keep_alpha).unwrap()
        );

        // Non-image / corrupt bytes fall through so resize reports a decode error.
        let bad = dir.join("error.html");
        std::fs::write(&bad, b"<html>502 Bad Gateway</html>").unwrap();
        let out_bad = dir.join("bad.jpg");
        assert!(!try_passthrough(&bad, 480, false, &out_bad).unwrap());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
