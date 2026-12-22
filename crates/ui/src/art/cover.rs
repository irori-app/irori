//! Aspect-aware `ObjectFit::Cover` thumbnail sizing and resolution for [`ArtStore`].
//!
//! `ArtStore` caches thumbnails by physical width bucket while preserving the
//! source image's aspect ratio. When a wide image (such as a `3.1:1` Steam hero
//! or `16:9` fallback) fills a taller container with `ObjectFit::Cover`, GPU
//! rendering scales the image to match the container's height. Requesting only
//! the container's width produces an under-resolved thumbnail that blurs on
//! narrow windows; this module computes the width needed to satisfy both
//! container axes without upscaling.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use gpui_kit::{App, Context, SharedString};

use super::cache::BurstGuard;
use super::scheduler::{ArtPriority, ArtScheduler, JobKey, is_job_cancelled};
use super::{
    Art, ArtKey, ArtStore, BUCKETS, DECODES, art_store, aspect_of, bucket, digest, local_path,
    original, original_path, produce, resize, thumb_path, try_passthrough,
};
use crate::state::backend;

/// Settle delay before flushing newly discovered aspect ratios to disk.
const ASPECT_SAVE_DELAY: Duration = Duration::from_secs(2);

const LEGACY_STEAM_ASSETS_PREFIX: &str =
    "https://shared.cloudflare.steamstatic.com/store_item_assets/";
const DIRECT_STEAM_ASSETS_PREFIX: &str = "https://shared.steamstatic.com/store_item_assets/";

/// Rewrite legacy Steam CDN asset URLs that now return a slow HTTP 301
/// redirect to `shared.steamstatic.com`, while callers keep the original URL
/// as the on-disk cache key so previously cached files remain valid.
pub(super) fn download_url(url: &str) -> Cow<'_, str> {
    match url.strip_prefix(LEGACY_STEAM_ASSETS_PREFIX) {
        Some(rest) => Cow::Owned(format!("{DIRECT_STEAM_ASSETS_PREFIX}{rest}")),
        None => Cow::Borrowed(url),
    }
}

/// Warm the disk cache and in-memory cover lookup for `url` without mounting
/// an image element yet (used to prefetch adjacent Big Picture hero backdrops).
pub fn prefetch_cover(url: &str, box_w: u32, box_h: u32, keep_alpha: bool, cx: &mut App) {
    if url.is_empty() {
        return;
    }
    art_store(cx).update(cx, |s, cx| {
        drop(s.get_cover_with_priority(url, box_w, box_h, keep_alpha, ArtPriority::Prefetch, cx));
    });
}

/// Minimum physical thumbnail width needed so an image with `aspect`
/// (`height / width`) fills a `box_w × box_h` container under `ObjectFit::Cover`
/// without upscaling either axis, clamped to the largest supported bucket.
pub(crate) fn cover_required_width(box_w: u32, box_h: u32, aspect: f32) -> u32 {
    let max_bucket = *BUCKETS.last().unwrap_or(&3840);
    if !aspect.is_finite() || aspect <= 0.0 || box_h == 0 {
        return box_w.min(max_bucket);
    }
    let by_height = (box_h as f32 / aspect).ceil();
    let by_height = if by_height.is_finite() && by_height > 0.0 {
        by_height.min(max_bucket as f32) as u32
    } else {
        0
    };
    box_w.max(by_height).min(max_bucket)
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CoverProduced {
    pub(crate) path: PathBuf,
    pub(crate) width: u32,
    pub(crate) aspect: Option<f32>,
    pub(crate) from_disk: bool,
}

enum DiskProbe {
    Hit {
        path: PathBuf,
        width: u32,
        aspect: f32,
    },
    Aspect(f32),
    Miss,
}

fn read_existing_aspect(url: &str, keep_alpha: bool) -> Option<f32> {
    if let Some(p) = local_path(url) {
        if irori_services::screenshots::is_video(&p) {
            return None;
        }
        return image::image_dimensions(&p)
            .ok()
            .and_then(|(w, h)| aspect_of(w, h));
    }
    let orig = original_path(url);
    if orig.is_file()
        && let Some(aspect) = image::image_dimensions(&orig)
            .ok()
            .and_then(|(w, h)| aspect_of(w, h))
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
        .and_then(|p| image::image_dimensions(&p).ok())
        .and_then(|(w, h)| aspect_of(w, h))
}

fn probe_disk_cover(url: &str, box_w: u32, box_h: u32, keep_alpha: bool) -> DiskProbe {
    let Some(aspect) = read_existing_aspect(url, keep_alpha) else {
        return DiskProbe::Miss;
    };
    let width = bucket(cover_required_width(box_w, box_h, aspect));
    let thumb = thumb_path(url, width, keep_alpha);
    if thumb.is_file() {
        DiskProbe::Hit {
            path: thumb,
            width,
            aspect,
        }
    } else {
        DiskProbe::Aspect(aspect)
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

/// Inspect a freshly downloaded (or local) source once on the blocking pool,
/// resolving the height-sufficient bucket and completing zero-decode passthrough
/// in the same hop so only downscaled images need a second blocking call.
fn prepare_downloaded_cover(
    url: &str,
    source: &Path,
    box_w: u32,
    box_h: u32,
    keep_alpha: bool,
) -> Result<CoverAfterDownload> {
    let aspect = image::image_dimensions(source)
        .ok()
        .and_then(|(w, h)| aspect_of(w, h));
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

/// Resolve the exact `ObjectFit::Cover` bucket for `url` inside `box_w × box_h`
/// off the UI thread, reusing an existing disk thumbnail without decoding when
/// already present and producing only the height-sufficient bucket otherwise.
pub(crate) async fn produce_cover(
    url: &str,
    box_w: u32,
    box_h: u32,
    keep_alpha: bool,
    scheduler: ArtScheduler,
    job_id: u64,
) -> Result<CoverProduced> {
    if let Some(local) = local_path(url).filter(|p| irori_core::util::is_svg_path(p)) {
        let check = local.clone();
        anyhow::ensure!(
            irori_core::task::spawn_blocking(move || {
                irori_core::util::validate_local_svg(&check, super::produce::MAX_LOCAL_SVG_BYTES)
            })
            .await?,
            "invalid or oversized local svg: {}",
            local.display()
        );
        scheduler.complete_without_download(job_id);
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
        DiskProbe::Hit {
            path,
            width,
            aspect,
        } => {
            scheduler.complete_without_download(job_id);
            Ok(CoverProduced {
                path,
                width,
                aspect: Some(aspect),
                from_disk: true,
            })
        }
        DiskProbe::Aspect(aspect) => {
            let width = bucket(cover_required_width(box_w, box_h, aspect));
            let thumb = thumb_path(url, width, keep_alpha);
            let path = produce(url, width, keep_alpha, thumb, scheduler.clone(), job_id).await?;
            scheduler.complete_without_download(job_id);
            Ok(CoverProduced {
                path,
                width,
                aspect: Some(aspect),
                from_disk: false,
            })
        }
        DiskProbe::Miss => {
            let source = original(url, &scheduler, job_id).await?;
            scheduler.complete_without_download(job_id);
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
                    let art_key = ArtKey { url, width, alpha };
                    self.pending.remove(&art_key);
                    self.stood_in.remove(&art_key);
                }
                JobKey::Cover { url, alpha } => {
                    let cover_key = (url, alpha);
                    self.cover_pending.remove(&cover_key);
                    self.cover_stood_in.remove(&cover_key);
                }
                JobKey::Ambient => {}
            }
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

    fn schedule_aspect_save(&mut self, cx: &mut Context<Self>) {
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

    /// Art for `url` sized to fill a `box_w × box_h` physical-pixel container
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
        let render_gen = if priority == ArtPriority::Visible {
            self.begin_render_pass(cx)
        } else {
            self.render_gen
        };
        let cover_key = (SharedString::from(url.to_string()), keep_alpha);
        let now = Instant::now();
        if self.cover_failed.is_blocked(&cover_key, now) {
            return Art::Missing;
        }
        let job_key = JobKey::Cover {
            url: cover_key.0.clone(),
            alpha: keep_alpha,
        };
        if self.cover_pending.contains(&cover_key) {
            self.scheduler.touch(&job_key, priority, render_gen);
            return self.cover_stand_in_or_loading(&cover_key, box_w);
        }
        irori_services::art_cache::note_used(&key_digest);
        self.cover_pending.insert(cover_key.clone());
        let shown = self.cover_stand_in_or_loading(&cover_key, box_w);
        let b = backend(cx);
        let scheduler = self.scheduler.clone();
        let job_id = scheduler.register(job_key, priority, render_gen);
        let url_owned = cover_key.0.to_string();
        let job = b.spawn(async move {
            produce_cover(&url_owned, box_w, box_h, keep_alpha, scheduler, job_id).await
        });
        let burst = BurstGuard::enter();
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            this.update(cx, |store, cx| {
                if let Err(ref e) = result
                    && is_job_cancelled(e)
                {
                    burst.finish(cx);
                    return;
                }
                store.cover_pending.remove(&cover_key);
                let flush_now = store.pending.is_empty() && store.cover_pending.is_empty();
                let stood_in = store.cover_stood_in.remove(&cover_key);
                match result {
                    Ok(done) => {
                        store.record_aspect(&cover_key.0, done.aspect, cx);
                        let art_key = ArtKey {
                            url: cover_key.0.clone(),
                            width: done.width,
                            alpha: keep_alpha,
                        };
                        if !done.from_disk && !stood_in {
                            store.arrived.insert(art_key.clone(), Instant::now());
                        }
                        let path: Arc<Path> = done.path.into();
                        store.note_shown(&art_key.url, &path, cx);
                        store.ready.insert(art_key, path);
                    }
                    Err(e) => {
                        tracing::debug!("art {}: {e:#}", cover_key.0);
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
        let Some(known) = self.aspects.get(url).copied() else {
            return false;
        };
        let width = match known {
            Some(aspect) => cover_required_width(box_w, box_h, aspect),
            None => box_w,
        };
        self.is_fresh(url, width, keep_alpha)
    }

    fn cover_stand_in_or_loading(&mut self, key: &(SharedString, bool), box_w: u32) -> Art {
        let target = bucket(box_w);
        let at = |width: u32| {
            self.ready.get(&ArtKey {
                url: key.0.clone(),
                width,
                alpha: key.1,
            })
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
                self.cover_stood_in.insert(key.clone());
                Art::Ready(path)
            }
            None => Art::Loading,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use irori_core::Paths;
    use irori_services::Backend;

    use super::*;
    use crate::art::art_store;

    static TEST_PATHS_ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();

    fn ensure_test_paths() -> &'static Path {
        TEST_PATHS_ROOT
            .get_or_init(|| {
                let dir = tempfile::tempdir().expect("create art cover test tempdir");
                Paths::init(Paths::under(dir.path()));
                dir
            })
            .path()
    }

    #[test]
    fn download_url_rewrites_legacy_steam_cloudflare_redirect() {
        let legacy = "https://shared.cloudflare.steamstatic.com/store_item_assets/steam/apps/65790/abc/library_hero_2x.jpg?t=1";
        assert_eq!(
            download_url(legacy),
            "https://shared.steamstatic.com/store_item_assets/steam/apps/65790/abc/library_hero_2x.jpg?t=1"
        );
        let direct = "https://shared.steamstatic.com/store_item_assets/steam/apps/65790/abc/library_hero_2x.jpg?t=1";
        assert!(matches!(download_url(direct), Cow::Borrowed(u) if u == direct));
        let other = "https://cdn.example.com/art.jpg";
        assert!(matches!(download_url(other), Cow::Borrowed(u) if u == other));
    }

    #[test]
    fn cover_required_width_scales_wide_art_for_container_height() {
        let hero_aspect = 1240.0 / 3840.0;
        // Narrow Continue Playing card (236x162) with 3.1:1 Steam hero must
        // request width >= 502 (bucket 720 -> 720x232), never bucket 240 (240x77).
        let narrow = cover_required_width(236, 162, hero_aspect);
        assert_eq!(narrow, 502);
        assert_eq!(bucket(narrow), 720);

        // Wide Continue Playing card (356x171) stays in the exact same 720 bucket.
        let wide = cover_required_width(356, 171, hero_aspect);
        assert_eq!(wide, 530);
        assert_eq!(bucket(wide), 720);

        // 16:9 hero in 236x162 needs 288 -> bucket 320 (320x180 >= 162).
        assert_eq!(cover_required_width(236, 162, 9.0 / 16.0), 288);
        assert_eq!(bucket(cover_required_width(236, 162, 9.0 / 16.0)), 320);

        // Favourites portrait card (FAVOURITE_REM = 8.0 -> 144x216) with 16:9
        // or 3.1:1 fallback art must scale by height instead of bucket 160.
        assert_eq!(bucket(cover_required_width(144, 216, 9.0 / 16.0)), 480);
        assert_eq!(bucket(cover_required_width(144, 216, hero_aspect)), 720);

        // Portrait grid cover (198x297) with 16:9 fallback vs standard 2:3 art.
        assert_eq!(bucket(cover_required_width(198, 297, 9.0 / 16.0)), 720);
        assert_eq!(cover_required_width(198, 297, 1.5), 198);
        assert_eq!(bucket(cover_required_width(198, 297, 1.5)), 240);

        // Banner cover (234x109) falling back to 3.1:1 hero needs bucket 480.
        assert_eq!(bucket(cover_required_width(234, 109, hero_aspect)), 480);

        // Edge cases stay bounded within BUCKETS.
        assert_eq!(cover_required_width(240, 160, 0.0), 240);
        assert_eq!(cover_required_width(240, 160, -1.0), 240);
        assert_eq!(cover_required_width(240, 160, f32::NAN), 240);
        assert_eq!(cover_required_width(240, 160, f32::INFINITY), 240);
        assert_eq!(cover_required_width(240, 0, hero_aspect), 240);
        assert_eq!(cover_required_width(240, 160, 0.0001), 3840);
    }

    #[test]
    fn produce_cover_picks_height_sufficient_bucket_for_wide_hero() {
        let root = ensure_test_paths();
        let src = root.join("wide-hero-test.jpg");
        image::RgbImage::from_pixel(1920, 620, image::Rgb([40, 90, 160]))
            .save_with_format(&src, image::ImageFormat::Jpeg)
            .expect("write synthetic hero");
        let url = src.to_string_lossy().to_string();
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let scheduler = ArtScheduler::new(2);

        let j1 = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 1);
        let narrow = rt
            .block_on(produce_cover(&url, 236, 162, false, scheduler.clone(), j1))
            .expect("produce narrow hero cover");
        assert_eq!(narrow.width, 720);
        assert!(!narrow.from_disk);
        let (w, h) = image::image_dimensions(&narrow.path).expect("read thumb dimensions");
        assert_eq!(w, 720);
        assert!(h >= 162, "expected thumb height >= 162, got {h}");

        // Widening the card to 356x171 hits the exact same 720 disk thumbnail.
        let j2 = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 1);
        let wide = rt
            .block_on(produce_cover(&url, 356, 171, false, scheduler.clone(), j2))
            .expect("reuse wide hero cover");
        assert_eq!(wide.width, 720);
        assert!(wide.from_disk);
        assert_eq!(wide.path, narrow.path);

        // A Favourites portrait card (144x216) using the same wide hero also hits 720 (h >= 216).
        let j3 = scheduler.register(JobKey::Ambient, ArtPriority::Visible, 1);
        let fav = rt
            .block_on(produce_cover(&url, 144, 216, false, scheduler, j3))
            .expect("reuse hero cover for favourites portrait");
        assert_eq!(fav.width, 720);
        assert!(fav.from_disk);
        assert!(h >= 216, "expected thumb height >= 216, got {h}");
    }

    #[gpui_kit::test]
    fn get_cover_hits_disk_synchronously_when_aspect_index_is_hydrated(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        ensure_test_paths();
        cx.executor().allow_parking();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend starts");
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::init(backend.clone(), cx);
        });

        let url = "https://example.invalid/hydrated-wide-hero.jpg";
        let thumb = thumb_path(url, 720, false);
        std::fs::create_dir_all(thumb.parent().expect("thumb parent")).expect("mkdir");
        image::RgbImage::from_pixel(720, 232, image::Rgb([30, 60, 90]))
            .save_with_format(&thumb, image::ImageFormat::Jpeg)
            .expect("write cached thumb");

        let mut hydrated = HashMap::new();
        hydrated.insert(digest(url), 1240.0 / 3840.0);
        let state = cx.update(|cx| {
            art_store(cx).update(cx, |s, cx| {
                s.hydrate_aspects(hydrated);
                s.get_cover(url, 236, 162, false, cx)
            })
        });
        assert_eq!(state, Art::Ready(thumb.into()));
    }

    #[gpui_kit::test]
    fn art_store_get_cover_resolves_and_resets_failures(cx: &mut gpui_kit::TestAppContext) {
        let root = ensure_test_paths();
        cx.executor().allow_parking();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).expect("backend starts");
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::init(backend.clone(), cx);
        });

        let src = root.join("store-hero-cover.jpg");
        image::RgbImage::from_pixel(1920, 620, image::Rgb([120, 80, 40]))
            .save_with_format(&src, image::ImageFormat::Jpeg)
            .expect("write synthetic hero");
        let url = src.to_string_lossy().to_string();

        let deadline = Instant::now() + Duration::from_secs(10);
        let ready_path = loop {
            let state = cx.update(|cx| {
                art_store(cx).update(cx, |s, cx| s.get_cover(&url, 236, 162, false, cx))
            });
            match state {
                Art::Ready(path) => break path,
                Art::Loading => {
                    assert!(Instant::now() < deadline, "get_cover timed out");
                    cx.run_until_parked();
                    std::thread::sleep(Duration::from_millis(10));
                }
                Art::Missing => panic!("expected hero cover to resolve, got Missing"),
            }
        };
        let file_name = ready_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        assert!(
            file_name.ends_with("-720.jpg"),
            "expected -720.jpg bucket for 3.1:1 hero in 236x162 card, got {file_name}"
        );

        // Resizing wider reuses the exact same 720 bucket synchronously.
        let wide_state = cx
            .update(|cx| art_store(cx).update(cx, |s, cx| s.get_cover(&url, 356, 171, false, cx)));
        assert_eq!(wide_state, Art::Ready(ready_path));

        // Missing file caches failure, and retry_failed / clear_volatile reset it.
        let missing = root.join("does-not-exist-cover.jpg");
        let missing_url = missing.to_string_lossy().to_string();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = cx.update(|cx| {
                art_store(cx).update(cx, |s, cx| s.get_cover(&missing_url, 236, 162, false, cx))
            });
            match state {
                Art::Missing => break,
                Art::Loading => {
                    assert!(Instant::now() < deadline, "missing get_cover timed out");
                    cx.run_until_parked();
                    std::thread::sleep(Duration::from_millis(10));
                }
                Art::Ready(p) => panic!("unexpected Ready for missing file: {}", p.display()),
            }
        }

        cx.update(|cx| {
            art_store(cx).update(cx, |s, cx| {
                assert!(!s.cover_failed.is_empty());
                s.retry_failed(cx);
                assert!(s.cover_failed.is_empty());
                s.clear_volatile();
                assert!(s.ready.is_empty());
                assert!(s.aspects.is_empty());
            });
        });
    }
}
