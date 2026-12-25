//! Streaming single-frame animated backdrop controller (`GIF` and `WebP`).
//!
//! Decodes strictly one frame at a time from disk with dimension, pixel,
//! file-size, and RGBA byte caps plus a safe frame-delay floor. Exposes exact
//! event-driven scheduling (`next_frame_delay() -> Option<Duration>`) returning
//! `None` when paused/evicted/static/finished, and immediately drops both the
//! RGBA buffer and OS file handle on pause/eviction/teardown.

use std::fs::{self, File};
use std::future::Future;
use std::io::{BufReader, Read as _, Seek as _, SeekFrom};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use image::codecs::{gif::GifDecoder, webp::WebPDecoder};
use image::metadata::LoopCount;
use image::{AnimationDecoder as _, ColorType, Delay, ImageDecoder as _, Limits, RgbaImage};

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

/// Clamp a raw frame delay to `[min_delay, max_delay]`, enforcing [`ABSOLUTE_MIN_FRAME_DELAY`].
pub fn clamp_frame_delay(raw: Duration, min_delay: Duration, max_delay: Duration) -> Duration {
    let floor = min_delay.max(ABSOLUTE_MIN_FRAME_DELAY);
    raw.clamp(floor, max_delay.max(floor))
}

fn delay_to_duration(delay: Delay) -> Duration {
    let (numer, denom) = delay.numer_denom_ms();
    if numer == 0 || denom == 0 {
        return Duration::ZERO;
    }
    let nanos = (u128::from(numer) * 1_000_000) / u128::from(denom);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

fn validate_dimensions(w: u32, h: u32, cfg: &BackdropConfig) -> Result<usize> {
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

fn open_checked_file(
    path: &Path,
    cfg: &BackdropConfig,
) -> Result<(BufReader<File>, BackdropFormat)> {
    let meta = fs::symlink_metadata(path).with_context(|| format!("stat {}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        bail!("animated backdrop must be a regular non-symlink file");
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

/// Probe animated backdrop headers and validate caps without decoding pixels.
pub fn probe_backdrop(path: &Path, config: &BackdropConfig) -> Result<BackdropInfo> {
    let (r, format) = open_checked_file(path, config)?;
    let (width, height, is_animated) = match format {
        BackdropFormat::Gif => {
            let (w, h) = GifDecoder::new(r).context("parse GIF")?.dimensions();
            (w, h, true)
        }
        BackdropFormat::WebP => {
            let d = WebPDecoder::new(r).context("parse WebP")?;
            let (w, h) = d.dimensions();
            (w, h, d.has_animation())
        }
    };
    let frame_rgba_bytes = validate_dimensions(width, height, config)?;
    Ok(BackdropInfo {
        format,
        width,
        height,
        is_animated,
        frame_rgba_bytes,
    })
}

struct ActiveStream {
    format: BackdropFormat,
    loop_count: LoopCount,
    frames: image::Frames<'static>,
    frames_yielded: usize,
}

enum OpenOutcome {
    Stream(ActiveStream),
    StaticFrame(DecodedFrame),
}

fn decode_static_webp(
    decoder: WebPDecoder<BufReader<File>>,
    width: u32,
    height: u32,
    expected_bytes: usize,
) -> Result<DecodedFrame> {
    let color = decoder.color_type();
    let total = usize::try_from(decoder.total_bytes()).context("WebP size overflow")?;
    let mut raw = vec![0u8; total];
    decoder.read_image(&mut raw).context("decode static WebP")?;
    let rgba = match color {
        ColorType::Rgba8 if raw.len() == expected_bytes => raw,
        ColorType::Rgb8 => {
            let mut out = Vec::with_capacity(expected_bytes);
            raw.chunks_exact(3).for_each(|c| {
                out.extend_from_slice(c);
                out.push(255);
            });
            out
        }
        other => bail!("unsupported static WebP color/size: {other:?}"),
    };
    Ok(DecodedFrame {
        width,
        height,
        rgba,
        delay: Duration::ZERO,
        frame_index: 0,
    })
}

fn open_backdrop_stream(path: &Path, cfg: &BackdropConfig) -> Result<OpenOutcome> {
    let (reader, format) = open_checked_file(path, cfg)?;
    let (loop_count, frames) = match format {
        BackdropFormat::Gif => {
            let mut d = GifDecoder::new(reader).context("open GIF decoder")?;
            let (w, h) = d.dimensions();
            validate_dimensions(w, h, cfg)?;
            let mut lim = Limits::default();
            lim.max_image_width = Some(cfg.max_width);
            lim.max_image_height = Some(cfg.max_height);
            lim.max_alloc = Some((cfg.max_frame_rgba_bytes as u64).saturating_mul(3));
            d.set_limits(lim).context("apply GIF decoder limits")?;
            (d.loop_count(), d.into_frames())
        }
        BackdropFormat::WebP => {
            let d = WebPDecoder::new(reader).context("open WebP decoder")?;
            let (w, h) = d.dimensions();
            let bytes = validate_dimensions(w, h, cfg)?;
            if !d.has_animation() {
                return Ok(OpenOutcome::StaticFrame(decode_static_webp(
                    d, w, h, bytes,
                )?));
            }
            (d.loop_count(), d.into_frames())
        }
    };
    Ok(OpenOutcome::Stream(ActiveStream {
        format,
        loop_count,
        frames,
        frames_yielded: 0,
    }))
}

/// Pure single-frame streaming controller for animated GIF and WebP backdrops.
#[derive(Default)]
pub struct AnimatedBackdropController {
    path: PathBuf,
    config: BackdropConfig,
    state: BackdropState,
    format: Option<BackdropFormat>,
    pause_reasons: BackdropPauseSet,
    stream: Option<ActiveStream>,
    current: Option<DecodedFrame>,
    resume_frame_index: usize,
    pending_resume_skip: usize,
    completed_loops: u32,
    terminal_state: Option<BackdropState>,
    total_frames_decoded: u64,
}

impl AnimatedBackdropController {
    pub fn new(path: PathBuf) -> Self {
        Self::with_config(path, BackdropConfig::default())
    }
    pub fn with_config(path: PathBuf, config: BackdropConfig) -> Self {
        Self {
            path,
            config,
            ..Self::default()
        }
    }
    pub fn state(&self) -> BackdropState {
        self.state
    }
    pub fn pause_reasons(&self) -> BackdropPauseSet {
        self.pause_reasons
    }
    pub fn is_paused(&self) -> bool {
        !self.pause_reasons.is_empty()
    }
    pub fn is_static(&self) -> bool {
        self.terminal_state == Some(BackdropState::Static)
    }
    pub fn has_open_handle(&self) -> bool {
        self.stream.is_some()
    }
    pub fn current_frame(&self) -> Option<&DecodedFrame> {
        self.current.as_ref()
    }
    pub fn current_frame_bytes(&self) -> usize {
        self.current.as_ref().map_or(0, DecodedFrame::byte_len)
    }
    pub fn total_frames_decoded(&self) -> u64 {
        self.total_frames_decoded
    }
    pub fn resume_frame_index(&self) -> usize {
        self.resume_frame_index
    }

    /// Exact delay until the next frame, or `None` when paused/evicted/static/finished.
    pub fn next_frame_delay(&self) -> Option<Duration> {
        if self.is_paused() || self.terminal_state.is_some() || self.stream.is_none() {
            return None;
        }
        self.current.as_ref().map(|f| f.delay)
    }

    /// Immediately evict the decoded RGBA buffer and close the file handle.
    pub fn evict(&mut self) {
        (self.current, self.stream) = (None, None);
        self.pending_resume_skip = self.resume_frame_index;
        if !self.is_paused() && self.state != BackdropState::Failed {
            self.state = BackdropState::Evicted;
        }
    }

    /// Pause playback for `reason`, immediately evicting memory and closing the handle.
    pub fn pause(&mut self, reason: BackdropPauseReason) {
        self.pause_reasons.insert(reason);
        (self.current, self.stream, self.state) = (None, None, BackdropState::Paused);
        if reason == BackdropPauseReason::ImmediateTeardown {
            (
                self.resume_frame_index,
                self.pending_resume_skip,
                self.completed_loops,
            ) = (0, 0, 0);
            self.terminal_state = None;
        } else {
            self.pending_resume_skip = self.resume_frame_index;
        }
    }

    /// Clear `reason`. Returns `true` when all pause triggers cleared and playback can resume.
    pub fn resume(&mut self, reason: BackdropPauseReason) -> bool {
        self.pause_reasons.remove(reason);
        if self.is_paused() {
            return false;
        }
        if let Some(terminal) = self.terminal_state {
            self.state = terminal;
            return false;
        }
        if self.state == BackdropState::Paused {
            self.state = BackdropState::Evicted;
        }
        true
    }

    pub fn teardown(&mut self) {
        self.pause(BackdropPauseReason::ImmediateTeardown);
    }

    /// Decode strictly one next frame into the single active slot.
    pub fn advance_frame(&mut self) -> Result<Option<&DecodedFrame>> {
        if self.is_paused() || self.terminal_state.is_some() {
            return Ok(None);
        }
        if self.stream.is_none() && !self.ensure_stream_open()? {
            return Ok(self.current.as_ref());
        }
        self.decode_one_from_stream(true)
    }

    /// Decode one frame and move its buffer out for zero-copy BGRA upload.
    pub fn advance_and_take_frame(&mut self) -> Result<Option<(DecodedFrame, Option<Duration>)>> {
        if self.advance_frame()?.is_none() {
            return Ok(None);
        }
        let next_delay = self.next_frame_delay();
        Ok(self.current.take().map(|f| (f, next_delay)))
    }

    fn ensure_stream_open(&mut self) -> Result<bool> {
        let opened = open_backdrop_stream(&self.path, &self.config)
            .inspect_err(|_| self.state = BackdropState::Failed)?;
        let OpenOutcome::Stream(mut stream) = opened else {
            let OpenOutcome::StaticFrame(frame) = opened else {
                bail!("unexpected open outcome");
            };
            (self.format, self.terminal_state, self.state) = (
                Some(BackdropFormat::WebP),
                Some(BackdropState::Static),
                BackdropState::Static,
            );
            self.total_frames_decoded = self.total_frames_decoded.saturating_add(1);
            self.current = Some(frame);
            return Ok(false);
        };
        self.format = Some(stream.format);
        let skip = match self.config.resume_policy {
            ResumePolicy::FromSavedFrame { max_skip } if self.pending_resume_skip <= max_skip => {
                self.pending_resume_skip
            }
            _ => 0,
        };
        self.pending_resume_skip = 0;
        for _ in 0..skip {
            match stream.frames.next() {
                Some(Ok(_)) => stream.frames_yielded = stream.frames_yielded.saturating_add(1),
                Some(Err(e)) => {
                    self.state = BackdropState::Failed;
                    return Err(anyhow::Error::from(e).context("skip backdrop frame"));
                }
                None => {
                    drop(stream);
                    let OpenOutcome::Stream(fresh) =
                        open_backdrop_stream(&self.path, &self.config)?
                    else {
                        self.state = BackdropState::Failed;
                        bail!("animated backdrop changed to static during resume");
                    };
                    (self.resume_frame_index, self.stream) = (0, Some(fresh));
                    return Ok(true);
                }
            }
        }
        self.stream = Some(stream);
        Ok(true)
    }

    fn decode_one_from_stream(
        &mut self,
        allow_loop_restart: bool,
    ) -> Result<Option<&DecodedFrame>> {
        match self.stream.as_mut().and_then(|s| s.frames.next()) {
            Some(Ok(raw)) => self.store_decoded_frame(raw),
            Some(Err(e)) => {
                (self.stream, self.state) = (None, BackdropState::Failed);
                Err(anyhow::Error::from(e).context("decode animated backdrop frame"))
            }
            None if allow_loop_restart => self.handle_loop_eof(),
            None => {
                (self.stream, self.state) = (None, BackdropState::Failed);
                bail!("animated backdrop became empty on loop restart")
            }
        }
    }

    fn store_decoded_frame(&mut self, raw: image::Frame) -> Result<Option<&DecodedFrame>> {
        let delay = clamp_frame_delay(
            delay_to_duration(raw.delay()),
            self.config.min_frame_delay,
            self.config.max_frame_delay,
        );
        let buf = raw.into_buffer();
        let (width, height) = buf.dimensions();
        validate_dimensions(width, height, &self.config)?;
        let rgba = buf.into_raw();
        if rgba.len() > self.config.max_frame_rgba_bytes {
            (self.stream, self.state) = (None, BackdropState::Failed);
            bail!("decoded frame RGBA {} B exceeds cap", rgba.len());
        }
        let frame_index = self.stream.as_mut().map_or(0, |s| {
            let idx = s.frames_yielded;
            s.frames_yielded = idx.saturating_add(1);
            idx
        });
        self.resume_frame_index = frame_index.saturating_add(1);
        self.total_frames_decoded = self.total_frames_decoded.saturating_add(1);
        self.current = Some(DecodedFrame {
            width,
            height,
            rgba,
            delay,
            frame_index,
        });
        self.state = BackdropState::Playing;
        Ok(self.current.as_ref())
    }

    fn handle_loop_eof(&mut self) -> Result<Option<&DecodedFrame>> {
        let (yielded, loop_count) = self.stream.take().map_or((0, LoopCount::Infinite), |s| {
            (s.frames_yielded, s.loop_count)
        });
        if yielded == 0 {
            self.state = BackdropState::Failed;
            bail!("animated backdrop contains no decodable frames");
        }
        if yielded == 1 {
            (self.terminal_state, self.state) =
                (Some(BackdropState::Static), BackdropState::Static);
            return Ok(None);
        }
        self.completed_loops = self.completed_loops.saturating_add(1);
        if matches!(loop_count, LoopCount::Finite(limit) if self.completed_loops >= limit.get()) {
            (self.terminal_state, self.state) =
                (Some(BackdropState::Finished), BackdropState::Finished);
            return Ok(None);
        }
        (self.resume_frame_index, self.pending_resume_skip) = (0, 0);
        if !self.ensure_stream_open()? {
            return Ok(self.current.as_ref());
        }
        self.decode_one_from_stream(false)
    }
}

/// Outcome of one off-thread decode step from [`BackdropSession`].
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

type WorkerReply = Result<(BackdropStep, usize)>;
type WorkerHandle = (
    mpsc::SyncSender<mpsc::SyncSender<WorkerReply>>,
    Option<JoinHandle<()>>,
);

#[derive(Default)]
struct SessionState {
    path: PathBuf,
    config: BackdropConfig,
    pause_reasons: BackdropPauseSet,
    resume_frame_index: usize,
    generation: u64,
    finished: bool,
    worker: Option<WorkerHandle>,
}

/// `Send + Sync` handle driving [`AnimatedBackdropController`] on an on-demand
/// worker thread that exits immediately whenever paused, static/finished, or dropped.
#[derive(Clone)]
pub struct BackdropSession(Arc<Mutex<SessionState>>);

impl BackdropSession {
    pub fn new(path: PathBuf, config: BackdropConfig) -> Self {
        Self(Arc::new(Mutex::new(SessionState {
            path,
            config,
            ..SessionState::default()
        })))
    }
    pub fn is_paused(&self) -> bool {
        self.0.lock().map_or(true, |s| !s.pause_reasons.is_empty())
    }
    pub fn has_live_worker(&self) -> bool {
        self.0.lock().is_ok_and(|s| s.worker.is_some())
    }
    fn pause_and_take_worker(&self, reason: BackdropPauseReason) -> Option<WorkerHandle> {
        self.0.lock().ok().and_then(|mut s| {
            s.pause_reasons.insert(reason);
            s.generation = s.generation.saturating_add(1);
            if reason == BackdropPauseReason::ImmediateTeardown {
                (s.resume_frame_index, s.finished) = (0, false);
            }
            s.worker.take()
        })
    }
    pub fn pause(&self, reason: BackdropPauseReason) {
        drop(self.pause_and_take_worker(reason));
    }
    /// Cancel caller timer slot and pause/evict the session atomically.
    pub fn pause_and_cancel<T>(&self, reason: BackdropPauseReason, timer: &mut Option<T>) {
        *timer = None;
        self.pause(reason);
    }
    /// Synchronous teardown waiting for the worker thread so the OS file handle is closed.
    pub fn teardown_and_wait(&self) {
        if let Some((tx, mut join)) =
            self.pause_and_take_worker(BackdropPauseReason::ImmediateTeardown)
        {
            drop(tx);
            if let Some(h) = join.take()
                && let Err(e) = h.join()
            {
                tracing::warn!("animated backdrop worker panicked during teardown: {e:?}");
            }
        }
    }
    pub fn resume(&self, reason: BackdropPauseReason) -> bool {
        self.0.lock().ok().is_some_and(|mut s| {
            s.pause_reasons.remove(reason);
            s.pause_reasons.is_empty() && !s.finished
        })
    }
    pub fn resume_session(&self, reason: BackdropPauseReason, idle_timer: bool) -> Option<Self> {
        (self.resume(reason) && idle_timer).then(|| self.clone())
    }
    pub fn step_next_frame(&self) -> Result<BackdropStep> {
        let (tx, epoch) = {
            let Ok(mut s) = self.0.lock() else {
                bail!("backdrop session lock poisoned")
            };
            if !s.pause_reasons.is_empty() {
                return Ok(BackdropStep::Paused);
            }
            if s.finished {
                return Ok(BackdropStep::Finished);
            }
            if s.worker.is_none() {
                let w =
                    spawn_backdrop_worker(s.path.clone(), s.config.clone(), s.resume_frame_index)?;
                s.worker = Some(w);
            }
            let Some((tx, _)) = s.worker.as_ref() else {
                return Ok(BackdropStep::Paused);
            };
            (tx.clone(), s.generation)
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let Some(worker_res) = tx.send(reply_tx).ok().and_then(|()| reply_rx.recv().ok()) else {
            return Ok(BackdropStep::Paused);
        };
        let (step, next_idx) = worker_res?;
        let Ok(mut s) = self.0.lock() else {
            return Ok(BackdropStep::Paused);
        };
        if s.generation != epoch || !s.pause_reasons.is_empty() {
            return Ok(BackdropStep::Paused);
        }
        s.resume_frame_index = next_idx;
        let ended = matches!(step, BackdropStep::Finished)
            || matches!(
                step,
                BackdropStep::Frame {
                    next_delay: None,
                    ..
                }
            );
        if ended {
            s.finished = true;
            drop(s.worker.take());
        }
        Ok(step)
    }
    pub fn step_next_image(&self) -> Option<(image::Frame, Option<Duration>)> {
        match self.step_next_frame() {
            Ok(BackdropStep::Frame {
                width: w,
                height: h,
                bgra,
                next_delay: d,
                ..
            }) => RgbaImage::from_raw(w, h, bgra).map(|b| (image::Frame::new(b), d)),
            Ok(BackdropStep::Paused | BackdropStep::Finished) => None,
            Err(err) => {
                tracing::warn!("animated backdrop decode failed: {err:#}");
                None
            }
        }
    }
    pub fn step_future(
        &self,
    ) -> impl Future<Output = Option<(image::Frame, Option<Duration>)>> + Send + 'static {
        let session = self.clone();
        async move { session.step_next_image() }
    }
}

/// Non-`Clone` RAII owner guaranteeing immediate teardown on drop.
pub struct BackdropOwner(BackdropSession);
impl BackdropOwner {
    pub fn new(path: PathBuf, config: BackdropConfig) -> Self {
        Self(BackdropSession::new(path, config))
    }
    pub fn with_defaults(path: PathBuf) -> Self {
        Self::new(path, BackdropConfig::default())
    }
    pub fn session(&self) -> BackdropSession {
        self.0.clone()
    }
}
impl Deref for BackdropOwner {
    type Target = BackdropSession;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl Drop for BackdropOwner {
    fn drop(&mut self) {
        self.0.pause(BackdropPauseReason::ImmediateTeardown);
    }
}

fn worker_step(ctrl: &mut AnimatedBackdropController) -> (WorkerReply, bool) {
    match ctrl.advance_and_take_frame() {
        Ok(Some((f, next_delay))) => {
            let done = next_delay.is_none();
            let (width, height, frame_index) = (f.width, f.height, f.frame_index);
            let step = BackdropStep::Frame {
                width,
                height,
                frame_index,
                bgra: f.into_bgra(),
                next_delay,
            };
            (Ok((step, ctrl.resume_frame_index())), done)
        }
        Ok(None) => (
            Ok((BackdropStep::Finished, ctrl.resume_frame_index())),
            true,
        ),
        Err(e) => (Err(e), true),
    }
}

fn spawn_backdrop_worker(path: PathBuf, cfg: BackdropConfig, idx: usize) -> Result<WorkerHandle> {
    let (tx, rx) = mpsc::sync_channel::<mpsc::SyncSender<WorkerReply>>(1);
    let join = thread::Builder::new()
        .name("irori-backdrop".to_string())
        .spawn(move || {
            let mut ctrl = AnimatedBackdropController::with_config(path, cfg);
            (ctrl.resume_frame_index, ctrl.pending_resume_skip) = (idx, idx);
            while let Ok(reply_tx) = rx.recv() {
                let (reply, exit) = worker_step(&mut ctrl);
                if reply_tx.send(reply).is_err() || exit {
                    break;
                }
            }
            ctrl.teardown();
        })
        .context("spawn animated backdrop worker thread")?;
    Ok((tx, Some(join)))
}

#[cfg(test)]
#[path = "animated_backdrop_tests.rs"]
mod tests;
