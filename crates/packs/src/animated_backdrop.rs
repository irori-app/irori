//! Streaming single-frame animated backdrop and artwork engine (`GIF` and `WebP`).
//!
//! Decodes strictly one frame at a time from disk with dimension, pixel,
//! file-size, and RGBA byte caps plus a safe frame-delay floor. Exposes exact
//! event-driven scheduling (`next_frame_delay() -> Option<Duration>`) returning
//! `None` when paused/evicted/static/finished, and immediately drops both the
//! RGBA buffer and OS file handle on pause/eviction/teardown.

use std::fs::{self, File};
use std::io::{BufReader, Read as _, Seek as _, SeekFrom};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use image::codecs::{gif::GifDecoder, webp::WebPDecoder};
use image::{AnimationDecoder as _, Delay, ImageDecoder as _, Limits, RgbaImage};

mod controller;
mod pool;
mod session;

pub use controller::AnimatedBackdropController;
pub use pool::{
    AnimatedArtPool, DEFAULT_MAX_CONCURRENT_SLOTS, DEFAULT_POOL_FRAME_BUDGET_BYTES, PoolSlotOutcome,
};
pub use session::{BackdropOwner, BackdropSession};

pub const MAX_BACKDROP_WIDTH: u32 = 3840;
pub const MAX_BACKDROP_HEIGHT: u32 = 2160;
pub const MAX_BACKDROP_PIXELS: u64 = (MAX_BACKDROP_WIDTH as u64) * (MAX_BACKDROP_HEIGHT as u64);
pub const MAX_FRAME_RGBA_BYTES: usize = (MAX_BACKDROP_PIXELS as usize) * 4;
pub const MAX_BACKDROP_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const ABSOLUTE_MIN_FRAME_DELAY: Duration = Duration::from_millis(16);
pub const DEFAULT_MIN_FRAME_DELAY: Duration = Duration::from_millis(20);
pub const DEFAULT_MAX_FRAME_DELAY: Duration = Duration::from_secs(60);
pub const DEFAULT_MAX_RESUME_SKIP_FRAMES: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackdropFormat {
    Gif,
    WebP,
}

/// Lifecycle triggers that pause playback, evict RGBA memory, and close the file handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BackdropPauseReason {
    WindowBlurred,
    HiddenToTray,
    GameRunning,
    ReducedMotion,
    ImmediateTeardown,
}

/// Allocation-free bitset of active [`BackdropPauseReason`] triggers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BackdropPauseSet(u8);

impl BackdropPauseSet {
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
    pub const fn contains(self, r: BackdropPauseReason) -> bool {
        (self.0 & (1 << (r as u8))) != 0
    }
    pub fn insert(&mut self, r: BackdropPauseReason) {
        self.0 |= 1 << (r as u8);
    }
    pub fn remove(&mut self, r: BackdropPauseReason) {
        self.0 &= !(1 << (r as u8));
    }
    pub const fn len(self) -> u32 {
        self.0.count_ones()
    }
}

/// How playback resumes after a pause/eviction closes the file stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumePolicy {
    FromFrameZero,
    FromSavedFrame { max_skip: usize },
}

impl Default for ResumePolicy {
    fn default() -> Self {
        Self::FromSavedFrame {
            max_skip: DEFAULT_MAX_RESUME_SKIP_FRAMES,
        }
    }
}

/// Safety caps and scheduling bounds for [`AnimatedBackdropController`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackdropConfig {
    pub max_width: u32,
    pub max_height: u32,
    pub max_pixels: u64,
    pub max_frame_rgba_bytes: usize,
    pub max_file_bytes: u64,
    pub min_frame_delay: Duration,
    pub max_frame_delay: Duration,
    pub resume_policy: ResumePolicy,
    /// Optional per-frame downscale ceiling (preserves aspect ratio via
    /// `FilterType::Triangle` before BGRA upload). `None` keeps native size.
    pub target_max_width: Option<u32>,
    pub target_max_height: Option<u32>,
    /// Whether symlink paths are allowed. Defaults to `false` so untrusted
    /// `.irori-pack.zip` archives reject symlinks strictly; local user-picked
    /// and RomM artwork paths opt in explicitly.
    pub allow_symlinks: bool,
}

impl Default for BackdropConfig {
    fn default() -> Self {
        Self {
            max_width: MAX_BACKDROP_WIDTH,
            max_height: MAX_BACKDROP_HEIGHT,
            max_pixels: MAX_BACKDROP_PIXELS,
            max_frame_rgba_bytes: MAX_FRAME_RGBA_BYTES,
            max_file_bytes: MAX_BACKDROP_FILE_BYTES,
            min_frame_delay: DEFAULT_MIN_FRAME_DELAY,
            max_frame_delay: DEFAULT_MAX_FRAME_DELAY,
            resume_policy: ResumePolicy::default(),
            target_max_width: None,
            target_max_height: None,
            allow_symlinks: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BackdropState {
    #[default]
    Idle,
    Playing,
    Static,
    Finished,
    Paused,
    Evicted,
    Failed,
}

/// Single decoded RGBA8 frame held in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub delay: Duration,
    pub frame_index: usize,
}

impl DecodedFrame {
    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }
    /// Convert RGBA8 pixels to GPUI BGRA8 channel order in place (zero extra allocation).
    pub fn into_bgra(mut self) -> Vec<u8> {
        self.rgba.chunks_exact_mut(4).for_each(|px| px.swap(0, 2));
        self.rgba
    }
}

/// Header-only probe result returned by [`probe_backdrop`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackdropInfo {
    pub format: BackdropFormat,
    pub width: u32,
    pub height: u32,
    pub is_animated: bool,
    pub frame_rgba_bytes: usize,
}

/// Outcome of one off-thread decode step from [`BackdropSession`] or [`AnimatedArtPool`].
#[derive(Debug)]
pub enum BackdropStep {
    Frame {
        width: u32,
        height: u32,
        bgra: Vec<u8>,
        next_delay: Option<Duration>,
        frame_index: usize,
    },
    Paused,
    Finished,
}

/// Clamp a raw frame delay to `[min_delay, max_delay]`, enforcing [`ABSOLUTE_MIN_FRAME_DELAY`].
pub fn clamp_frame_delay(raw: Duration, min_delay: Duration, max_delay: Duration) -> Duration {
    let floor = min_delay.max(ABSOLUTE_MIN_FRAME_DELAY);
    raw.clamp(floor, max_delay.max(floor))
}

pub(super) fn delay_to_duration(delay: Delay) -> Duration {
    let (numer, denom) = delay.numer_denom_ms();
    if numer == 0 || denom == 0 {
        return Duration::ZERO;
    }
    let nanos = (u128::from(numer) * 1_000_000) / u128::from(denom);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

pub(super) fn validate_dimensions(w: u32, h: u32, cfg: &BackdropConfig) -> Result<usize> {
    if w == 0 || h == 0 || w > cfg.max_width || h > cfg.max_height {
        bail!("backdrop {w}x{h} outside cap");
    }
    let px = u64::from(w) * u64::from(h);
    let bytes = usize::try_from(px.saturating_mul(4)).context("RGBA byte overflow")?;
    if px > cfg.max_pixels || bytes > cfg.max_frame_rgba_bytes {
        bail!("backdrop frame ({px} px, {bytes} B) exceeds cap");
    }
    Ok(bytes)
}

pub(super) fn downscale_rgba(buf: RgbaImage, max_w: Option<u32>, max_h: Option<u32>) -> RgbaImage {
    if max_w.is_none() && max_h.is_none() {
        return buf;
    }
    let (w, h) = buf.dimensions();
    let cap_w = max_w.unwrap_or(u32::MAX).max(1);
    let cap_h = max_h.unwrap_or(u32::MAX).max(1);
    if w <= cap_w && h <= cap_h {
        return buf;
    }
    let scale = (f64::from(cap_w) / f64::from(w)).min(f64::from(cap_h) / f64::from(h));
    let nw = ((f64::from(w) * scale).round() as u32).clamp(1, cap_w);
    let nh = ((f64::from(h) * scale).round() as u32).clamp(1, cap_h);
    image::imageops::resize(&buf, nw, nh, image::imageops::FilterType::Triangle)
}

pub(super) fn open_checked_file(
    path: &Path,
    cfg: &BackdropConfig,
) -> Result<(BufReader<File>, BackdropFormat)> {
    let meta = if cfg.allow_symlinks {
        fs::metadata(path).with_context(|| format!("stat {}", path.display()))?
    } else {
        let m = fs::symlink_metadata(path).with_context(|| format!("stat {}", path.display()))?;
        if m.file_type().is_symlink() {
            bail!("animated backdrop must be a regular non-symlink file");
        }
        m
    };
    if !meta.file_type().is_file() {
        bail!("animated backdrop must be a regular file");
    }
    if meta.len() == 0 || meta.len() > cfg.max_file_bytes {
        bail!("backdrop file size {} B outside cap", meta.len());
    }
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut r = BufReader::new(file);
    let mut hdr = [0u8; 12];
    let n = r.read(&mut hdr).context("read magic bytes")?;
    r.seek(SeekFrom::Start(0)).context("rewind reader")?;
    let s = hdr.get(..n).unwrap_or(&[]);
    let fmt = if s.len() >= 6 && (s.starts_with(b"GIF87a") || s.starts_with(b"GIF89a")) {
        BackdropFormat::Gif
    } else if s.len() >= 12 && s.get(0..4) == Some(b"RIFF") && s.get(8..12) == Some(b"WEBP") {
        BackdropFormat::WebP
    } else {
        bail!("unsupported animated backdrop format (expected GIF or WebP)");
    };
    Ok((r, fmt))
}

/// Probe animated backdrop headers and validate caps.
///
/// For WebP, checks the `VP8X` animation bit from headers only. For GIF,
/// validates dimensions and decoder limits, then probes up to 2 frames so
/// single-frame static GIFs immediately report `is_animated == false`.
pub fn probe_backdrop(path: &Path, config: &BackdropConfig) -> Result<BackdropInfo> {
    let (r, format) = open_checked_file(path, config)?;
    let (width, height, is_animated, frame_rgba_bytes) = match format {
        BackdropFormat::Gif => {
            let mut d = GifDecoder::new(r).context("parse GIF")?;
            let (w, h) = d.dimensions();
            let bytes = validate_dimensions(w, h, config)?;
            let mut lim = Limits::default();
            lim.max_image_width = Some(config.max_width);
            lim.max_image_height = Some(config.max_height);
            lim.max_alloc = Some((config.max_frame_rgba_bytes as u64).saturating_mul(3));
            d.set_limits(lim).context("apply GIF probe limits")?;
            let mut frames = d.into_frames();
            let first = frames.next().context("GIF contains no frames")?;
            first.context("decode first GIF frame")?;
            let animated = matches!(frames.next(), Some(Ok(_)));
            (w, h, animated, bytes)
        }
        BackdropFormat::WebP => {
            let d = WebPDecoder::new(r).context("parse WebP")?;
            let (w, h) = d.dimensions();
            let bytes = validate_dimensions(w, h, config)?;
            (w, h, d.has_animation(), bytes)
        }
    };
    Ok(BackdropInfo {
        format,
        width,
        height,
        is_animated,
        frame_rgba_bytes,
    })
}

#[cfg(test)]
#[path = "animated_backdrop_tests.rs"]
mod tests;
