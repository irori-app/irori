//! Off-UI-thread probing and original-file resolution for optional animated
//! game artwork (`GIF` and `WebP`).
//!
//! Preserves raw animated originals under `<cache>/images/orig/<digest>` via
//! [`irori_core::Paths::art_original`] (cleaned automatically by
//! `irori_services::art_cache::paths::forget_files` and `art_cache::trim`)
//! without flattening them to static JPEG/PNG thumbnails.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::Paths;
use irori_packs::animated_backdrop::{
    AnimatedArtPool, BackdropConfig, BackdropFormat, BackdropPauseReason, probe_backdrop,
};
use irori_services::art_cache::paths::{bucket, digest, download_url};
use irori_services::art_cache::pipeline;

/// Maximum animated artwork file size (16 MiB).
pub const MAX_ANIMATED_ART_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum animated artwork dimension on either axis.
pub const MAX_ANIMATED_ART_DIM: u32 = 1920;
/// Maximum animated artwork pixel count per frame.
pub const MAX_ANIMATED_ART_PIXELS: u64 =
    (MAX_ANIMATED_ART_DIM as u64) * (MAX_ANIMATED_ART_DIM as u64);
/// Maximum single-frame RGBA byte budget for animated artwork (16 MiB).
pub const MAX_ANIMATED_ART_FRAME_BYTES: usize = 16 * 1024 * 1024;
/// Upper bound on cached URL probe results in [`AnimatedArtEngine`].
const DEFAULT_MAX_PROBE_ENTRIES: usize = 2048;

const FETCH_TIMEOUT: Duration = Duration::from_secs(20);

/// Result of probing a game artwork URL or local path for animation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnimatedArtProbe {
    /// Static image, unsupported format, or asset outside safety caps.
    Static,
    /// Verified multi-frame animated GIF or WebP ready for streaming playback.
    Animated {
        path: PathBuf,
        width: u32,
        height: u32,
        format: BackdropFormat,
        allow_symlinks: bool,
    },
}

/// Fast zero-I/O check indicating whether `url` might point to an animated
/// `GIF` or `WebP` asset.
///
/// Immediately returns `false` for known static raster/vector extensions
/// (`.jpg`, `.jpeg`, `.png`, `.bmp`, `.ico`, `.svg`, `.avif`, `.tga`) so dense
/// static libraries perform zero extra probes or downloads.
pub fn url_could_be_animated(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let Some(ext) = Path::new(without_query)
        .extension()
        .and_then(|e| e.to_str())
    else {
        return true;
    };
    !matches!(
        ext.to_ascii_lowercase().as_str(),
        "jpg" | "jpeg" | "png" | "bmp" | "ico" | "svg" | "avif" | "tga"
    )
}

/// Build a [`BackdropConfig`] enforcing animated game artwork safety caps.
pub fn artwork_backdrop_config(
    target_max_width: Option<u32>,
    target_max_height: Option<u32>,
    allow_symlinks: bool,
) -> BackdropConfig {
    BackdropConfig {
        max_width: MAX_ANIMATED_ART_DIM,
        max_height: MAX_ANIMATED_ART_DIM,
        max_pixels: MAX_ANIMATED_ART_PIXELS,
        max_frame_rgba_bytes: MAX_ANIMATED_ART_FRAME_BYTES,
        max_file_bytes: MAX_ANIMATED_ART_BYTES,
        target_max_width,
        target_max_height,
        allow_symlinks,
        ..BackdropConfig::default()
    }
}

/// Resolve a `file://` URL or absolute filesystem path to a local [`PathBuf`].
pub fn local_art_path(url: &str) -> Option<PathBuf> {
    let trimmed = url.trim();
    if let Some(rest) = trimmed.strip_prefix("file://") {
        if let Some(stripped) = rest.strip_prefix("localhost") {
            return Some(PathBuf::from(stripped));
        }
        return Some(PathBuf::from(rest));
    }
    let path = Path::new(trimmed);
    path.is_absolute().then(|| path.to_path_buf())
}

fn probe_local_file(path: PathBuf, allow_symlinks: bool) -> AnimatedArtProbe {
    let cfg = artwork_backdrop_config(None, None, allow_symlinks);
    match probe_backdrop(&path, &cfg) {
        Ok(info) if info.is_animated => AnimatedArtProbe::Animated {
            path,
            width: info.width,
            height: info.height,
            format: info.format,
            allow_symlinks,
        },
        _ => AnimatedArtProbe::Static,
    }
}

async fn download_original_bounded(url: &str, dest: &Path) -> Result<()> {
    let fetch_url = download_url(url);
    let mut resp = irori_core_io::http::client()
        .get(fetch_url.as_ref())
        .timeout(FETCH_TIMEOUT)
        .send()
        .await
        .with_context(|| format!("fetching animated art {url}"))?
        .error_for_status()
        .with_context(|| format!("HTTP error fetching animated art {url}"))?;
    if let Some(len) = resp.content_length()
        && len > MAX_ANIMATED_ART_BYTES
    {
        bail!("animated art {url} exceeds {MAX_ANIMATED_ART_BYTES} B limit ({len} B)");
    }
    let prealloc = resp
        .content_length()
        .and_then(|n| usize::try_from(n.min(256 * 1024)).ok())
        .unwrap_or(0);
    let mut bytes = Vec::with_capacity(prealloc);
    while let Some(chunk) = resp
        .chunk()
        .await
        .with_context(|| format!("reading animated art body {url}"))?
    {
        if (bytes.len() as u64).saturating_add(chunk.len() as u64) > MAX_ANIMATED_ART_BYTES {
            bail!("animated art {url} exceeds {MAX_ANIMATED_ART_BYTES} B limit");
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        bail!("animated art {url} returned empty body");
    }
    let write_path = dest.to_path_buf();
    irori_core::task::spawn_blocking(move || {
        irori_core_io::json_store::write_bytes(&write_path, &bytes)
    })
    .await
    .context("joining animated art write")??;
    Ok(())
}

fn is_regular_non_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file() && m.len() > 0)
}

/// Probe `url` off the UI thread and return [`AnimatedArtProbe::Animated`]
/// when it resolves to a valid multi-frame GIF or WebP within safety caps.
///
/// Local paths (including RomM covers and user-picked files) allow symlinks so
/// symlinked artwork/ROM directories work on Linux; cached remote originals
/// under `<cache>/images/orig/<digest>` enforce strict non-symlink checks.
pub async fn probe_animated_art(url: &str) -> Result<AnimatedArtProbe> {
    probe_animated_art_inner(url, irori_core_io::net::working_offline()).await
}

async fn probe_animated_art_inner(url: &str, offline: bool) -> Result<AnimatedArtProbe> {
    if !url_could_be_animated(url) {
        return Ok(AnimatedArtProbe::Static);
    }
    if let Some(local) = local_art_path(url) {
        return irori_core::task::spawn_blocking(move || probe_local_file(local, true))
            .await
            .context("joining local animated art probe");
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Ok(AnimatedArtProbe::Static);
    }
    let orig = Paths::get().art_original(url);
    let check_path = orig.clone();
    let has_orig = irori_core::task::spawn_blocking(move || is_regular_non_symlink(&check_path))
        .await
        .context("checking cached art original")?;
    if !has_orig {
        let key = digest(url);
        let url_lock = pipeline::inflight_lock(&key);
        let _url_guard = url_lock.lock().await;
        let recheck = orig.clone();
        let present = irori_core::task::spawn_blocking(move || is_regular_non_symlink(&recheck))
            .await
            .context("rechecking cached art original")?;
        if !present {
            if offline {
                return Err(irori_core_io::net::WorkingOffline.into());
            }
            download_original_bounded(url, &orig).await?;
        }
    }
    irori_core::task::spawn_blocking(move || probe_local_file(orig, false))
        .await
        .context("joining cached animated art probe")
}

enum ProbeEntry {
    Pending,
    Static,
    Animated {
        path: PathBuf,
        width: u32,
        height: u32,
        allow_symlinks: bool,
    },
}

/// Action returned by [`AnimatedArtEngine::request_slot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotRequest {
    None,
    StartProbe,
    Active {
        key: String,
        start_step: bool,
        finished: bool,
        evicted: Vec<String>,
    },
}

/// Pure backend-layer coordinator pairing [`AnimatedArtPool`] with bounded URL
/// probe caching, physical-bucket slot keying, and missed-tick eviction state
/// so `irori-ui` only owns GPUI `RenderImage` textures and timers.
pub struct AnimatedArtEngine {
    pub pool: AnimatedArtPool,
    probes: HashMap<String, ProbeEntry>,
    probe_order: VecDeque<String>,
    max_probes: usize,
    missed_ticks: HashMap<String, u8>,
}

impl Default for AnimatedArtEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AnimatedArtEngine {
    pub fn new() -> Self {
        Self::with_probe_cap(DEFAULT_MAX_PROBE_ENTRIES)
    }

    fn with_probe_cap(max_probes: usize) -> Self {
        Self {
            pool: AnimatedArtPool::with_defaults(),
            probes: HashMap::new(),
            probe_order: VecDeque::new(),
            max_probes: max_probes.max(1),
            missed_ticks: HashMap::new(),
        }
    }

    fn insert_probe(&mut self, url: String, entry: ProbeEntry) {
        let is_new = !self.probes.contains_key(&url);
        if is_new && self.probes.len() >= self.max_probes {
            self.evict_probes_to_fit();
        }
        self.probes.insert(url.clone(), entry);
        if is_new {
            self.probe_order.push_back(url);
        }
    }

    fn evict_probes_to_fit(&mut self) {
        let active_keys = self.pool.active_keys();
        let mut checked = 0usize;
        let max_checks = self.probe_order.len();
        while self.probes.len() >= self.max_probes && checked < max_checks {
            checked += 1;
            let Some(candidate) = self.probe_order.pop_front() else {
                break;
            };
            let is_pending = matches!(self.probes.get(&candidate), Some(ProbeEntry::Pending));
            let is_active = active_keys.iter().any(|k| {
                k.strip_prefix(candidate.as_str())
                    .is_some_and(|r| r.starts_with('@'))
            });
            if is_pending || is_active {
                self.probe_order.push_back(candidate);
                continue;
            }
            self.probes.remove(&candidate);
        }
    }

    pub fn request_slot(
        &mut self,
        url: &str,
        (max_w, max_h): (u32, u32),
        active: bool,
    ) -> SlotRequest {
        if self.pool.is_paused() {
            return SlotRequest::None;
        }
        let (path, w, h, allow_symlinks) = match self.probes.get(url) {
            Some(ProbeEntry::Animated {
                path,
                width,
                height,
                allow_symlinks,
            }) => (path.clone(), *width, *height, *allow_symlinks),
            Some(ProbeEntry::Pending | ProbeEntry::Static) => return SlotRequest::None,
            None => {
                self.insert_probe(url.to_owned(), ProbeEntry::Pending);
                return SlotRequest::StartProbe;
            }
        };
        let (bw, bh) = (bucket(max_w.max(1)), bucket(max_h.max(1)));
        let key = format!("{url}@{bw}x{bh}");
        let est = (w.min(bw) as usize)
            .saturating_mul(h.min(bh) as usize)
            .saturating_mul(4);
        let cfg = artwork_backdrop_config(Some(bw), Some(bh), allow_symlinks);
        let out = self.pool.register_slot(key.clone(), path, cfg, active, est);
        for evicted in &out.evicted {
            self.missed_ticks.remove(evicted);
        }
        if !out.admitted {
            return SlotRequest::None;
        }
        self.missed_ticks.insert(key.clone(), 0);
        SlotRequest::Active {
            key,
            start_step: out.start_step,
            finished: out.finished,
            evicted: out.evicted,
        }
    }

    pub fn finish_probe(&mut self, url: String, result: Option<AnimatedArtProbe>) -> bool {
        let entry = match result {
            Some(AnimatedArtProbe::Animated {
                path,
                width,
                height,
                allow_symlinks,
                ..
            }) => ProbeEntry::Animated {
                path,
                width,
                height,
                allow_symlinks,
            },
            _ => ProbeEntry::Static,
        };
        let animated = matches!(entry, ProbeEntry::Animated { .. });
        self.insert_probe(url, entry);
        animated
    }

    /// Record a decoded frame tick; returns `false` when the slot went
    /// unrendered for 2 consecutive ticks and was evicted from the pool.
    pub fn record_tick(&mut self, key: &str, first: bool) -> bool {
        if self.pool.is_paused() {
            return false;
        }
        let next = if first {
            0
        } else {
            self.missed_ticks
                .get(key)
                .copied()
                .unwrap_or(0)
                .saturating_add(1)
        };
        if next >= 2 {
            self.missed_ticks.remove(key);
            self.pool.remove_slot(key);
            return false;
        }
        self.missed_ticks.insert(key.to_owned(), next);
        true
    }

    pub fn set_paused(&mut self, reason: BackdropPauseReason, paused: bool) -> Vec<String> {
        if paused {
            self.missed_ticks.clear();
            self.pool.set_global_pause(reason, true);
            Vec::new()
        } else if self.pool.set_global_pause(reason, false) {
            self.pool
                .active_keys()
                .into_iter()
                .filter(|k| !self.pool.is_slot_finished(k))
                .collect()
        } else {
            Vec::new()
        }
    }

    pub fn evict_all(&mut self) {
        self.missed_ticks.clear();
        self.pool.clear_all();
    }

    pub fn clear_cache(&mut self) {
        self.evict_all();
        self.probes.clear();
        self.probes.shrink_to_fit();
        self.probe_order.clear();
        self.probe_order.shrink_to_fit();
    }

    pub fn forget_urls(&mut self, urls: &[String]) -> Vec<String> {
        let mut dropped = Vec::new();
        for url in urls {
            self.probes.remove(url);
            self.probe_order.retain(|u| u != url);
            let prefix = format!("{url}@");
            let keys: Vec<String> = self
                .pool
                .active_keys()
                .into_iter()
                .filter(|k| k.starts_with(&prefix))
                .collect();
            for key in keys {
                self.missed_ticks.remove(&key);
                self.pool.remove_slot(&key);
                dropped.push(key);
            }
        }
        dropped
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::sync::OnceLock;

    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{Delay, Frame, Rgba, RgbaImage};
    use irori_depot::test_server::{Resp, TestServer};

    use super::*;

    fn init_test_paths() -> &'static Path {
        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        let dir = ROOT.get_or_init(|| {
            let tmp = tempfile::tempdir().expect("tempdir");
            let _ = Paths::init(Paths::under(tmp.path()));
            tmp
        });
        dir.path()
    }

    fn make_gif_bytes(frames: usize) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new_with_speed(&mut out, 30);
            enc.set_repeat(Repeat::Infinite).expect("repeat");
            for i in 0..frames {
                let img = RgbaImage::from_pixel(16, 16, Rgba([(i * 60) as u8, 80, 190, 255]));
                enc.encode_frame(Frame::from_parts(
                    img,
                    0,
                    0,
                    Delay::from_numer_denom_ms(40, 1),
                ))
                .expect("encode");
            }
        }
        out
    }

    #[test]
    fn url_could_be_animated_skips_known_static_extensions() {
        assert!(!url_could_be_animated("https://cdn.example/cover.jpg"));
        assert!(!url_could_be_animated("https://cdn.example/cover.JPEG?v=2"));
        assert!(!url_could_be_animated("https://cdn.example/logo.png#frag"));
        assert!(!url_could_be_animated("/tmp/icon.svg"));
        assert!(!url_could_be_animated(""));

        assert!(url_could_be_animated(
            "https://cdn.steamgriddb.com/grid/abc.webp"
        ));
        assert!(url_could_be_animated("https://cdn.example/anim.GIF?t=1"));
        assert!(url_could_be_animated(
            "https://romm.local/api/roms/42/cover"
        ));
        assert!(url_could_be_animated("/games/art/cover.webp"));
    }

    #[tokio::test]
    async fn probes_local_animated_static_and_symlinked_gifs() {
        let _ = init_test_paths();
        let tmp = tempfile::tempdir().expect("tempdir");

        let anim = tmp.path().join("anim.gif");
        std::fs::write(&anim, make_gif_bytes(3)).expect("write anim gif");
        let res = probe_animated_art(anim.to_str().expect("utf8"))
            .await
            .expect("probe anim");
        assert!(matches!(
            res,
            AnimatedArtProbe::Animated {
                width: 16,
                height: 16,
                format: BackdropFormat::Gif,
                allow_symlinks: true,
                ..
            }
        ));

        let single = tmp.path().join("static.gif");
        std::fs::write(&single, make_gif_bytes(1)).expect("write static gif");
        let res_static = probe_animated_art(single.to_str().expect("utf8"))
            .await
            .expect("probe static");
        assert_eq!(res_static, AnimatedArtProbe::Static);

        #[cfg(unix)]
        {
            let link = tmp.path().join("linked.gif");
            std::os::unix::fs::symlink(&anim, &link).expect("symlink");
            let res_link = probe_animated_art(link.to_str().expect("utf8"))
                .await
                .expect("probe link");
            assert!(matches!(
                res_link,
                AnimatedArtProbe::Animated {
                    allow_symlinks: true,
                    ..
                }
            ));
        }
    }

    #[tokio::test]
    async fn downloads_remote_animated_gif_into_art_original_without_flattening() {
        let _ = init_test_paths();
        let gif_bytes = make_gif_bytes(4);
        let server_bytes = gif_bytes.clone();
        let server = TestServer::start(move |req| match req.path.as_str() {
            "/grid/anim.gif" => Resp {
                status: 200,
                body: server_bytes.clone(),
                headers: vec![("Content-Type".into(), "image/gif".into())],
                ..Default::default()
            },
            "/grid/static.jpg" => Resp {
                status: 200,
                body: b"not-called".to_vec(),
                headers: vec![("Content-Type".into(), "image/jpeg".into())],
                ..Default::default()
            },
            _ => Resp::status(404),
        });

        let url = server.url("/grid/anim.gif");
        let probed = probe_animated_art(&url).await.expect("probe remote gif");
        let expected_orig = Paths::get().art_original(&url);
        assert!(matches!(
            probed,
            AnimatedArtProbe::Animated {
                ref path,
                width: 16,
                height: 16,
                format: BackdropFormat::Gif,
                allow_symlinks: false,
            } if path == &expected_orig
        ));
        // Raw animated bytes preserved untouched in art_original.
        assert_eq!(
            std::fs::read(&expected_orig).expect("read cached orig"),
            gif_bytes
        );

        // Static .jpg skips network entirely.
        let jpg_url = server.url("/grid/static.jpg");
        assert_eq!(
            probe_animated_art(&jpg_url).await.expect("skip jpg"),
            AnimatedArtProbe::Static
        );
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/grid/anim.gif");
        drop(File::open(&expected_orig).expect("orig readable"));
    }

    #[tokio::test]
    async fn probe_animated_art_deduplicates_inflight_and_respects_offline() {
        let _ = init_test_paths();
        let gif_bytes = make_gif_bytes(3);
        let server_bytes = gif_bytes.clone();
        let server = TestServer::start(move |req| match req.path.as_str() {
            "/grid/dedup.gif" => {
                std::thread::sleep(Duration::from_millis(40));
                Resp {
                    status: 200,
                    body: server_bytes.clone(),
                    headers: vec![("Content-Type".into(), "image/gif".into())],
                    ..Default::default()
                }
            }
            "/grid/offline.gif" => Resp {
                status: 200,
                body: server_bytes.clone(),
                headers: vec![("Content-Type".into(), "image/gif".into())],
                ..Default::default()
            },
            _ => Resp::status(404),
        });

        // Two concurrent probes for the same uncached URL share one inflight download.
        let dedup_url = server.url("/grid/dedup.gif");
        let (a, b) = tokio::join!(
            probe_animated_art_inner(&dedup_url, false),
            probe_animated_art_inner(&dedup_url, false)
        );
        assert!(matches!(
            a.expect("probe a"),
            AnimatedArtProbe::Animated { .. }
        ));
        assert!(matches!(
            b.expect("probe b"),
            AnimatedArtProbe::Animated { .. }
        ));
        assert_eq!(
            server.requests().len(),
            1,
            "concurrent probes must deduplicate via pipeline::inflight_lock"
        );

        // Already-cached orig still probes cleanly when offline.
        assert!(matches!(
            probe_animated_art_inner(&dedup_url, true)
                .await
                .expect("cached orig offline"),
            AnimatedArtProbe::Animated { .. }
        ));

        // Uncached remote URL fails with WorkingOffline without making any HTTP request.
        let offline_url = server.url("/grid/offline.gif");
        let err = probe_animated_art_inner(&offline_url, true)
            .await
            .expect_err("offline probe of uncached remote URL must fail");
        assert!(
            irori_core_io::net::WorkingOffline::of(&err),
            "expected WorkingOffline error, got {err:#}"
        );
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn animated_art_engine_bounds_probes_without_evicting_pending_or_active() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let anim = tmp.path().join("bounded.gif");
        std::fs::write(&anim, make_gif_bytes(3)).expect("write gif");

        let mut engine = AnimatedArtEngine::with_probe_cap(4);
        // 1. Pending probe URL.
        assert_eq!(
            engine.request_slot("https://cdn.example/pending.gif", (240, 360), true),
            SlotRequest::StartProbe
        );
        // 2. Active animated slot URL.
        let active_url = "https://cdn.example/active.gif".to_string();
        assert!(engine.finish_probe(
            active_url.clone(),
            Some(AnimatedArtProbe::Animated {
                path: anim,
                width: 16,
                height: 16,
                format: BackdropFormat::Gif,
                allow_symlinks: true,
            }),
        ));
        assert!(matches!(
            engine.request_slot(&active_url, (240, 360), true),
            SlotRequest::Active { .. }
        ));
        // 3. Flood with 12 static probes beyond cap=4.
        for i in 0..12 {
            engine.finish_probe(format!("https://cdn.example/static-{i}.webp"), None);
        }
        assert!(
            engine.probes.len() <= 4,
            "probe cache must stay bounded at cap 4, got {}",
            engine.probes.len()
        );
        assert!(
            matches!(
                engine.probes.get("https://cdn.example/pending.gif"),
                Some(ProbeEntry::Pending)
            ),
            "in-flight pending probe must never be evicted"
        );
        assert!(
            matches!(
                engine.probes.get(&active_url),
                Some(ProbeEntry::Animated { .. })
            ),
            "active pool slot probe must never be evicted"
        );
    }
}
