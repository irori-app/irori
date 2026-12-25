//! Streaming single-frame controller (`AnimatedBackdropController`) for GIF and WebP.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use image::codecs::{gif::GifDecoder, webp::WebPDecoder};
use image::metadata::LoopCount;
use image::{AnimationDecoder as _, ColorType, ImageDecoder as _, Limits, RgbaImage};

use super::{
    BackdropConfig, BackdropFormat, BackdropPauseReason, BackdropPauseSet, BackdropState,
    DecodedFrame, ResumePolicy, clamp_frame_delay, delay_to_duration, downscale_rgba,
    open_checked_file, validate_dimensions,
};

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
    cfg: &BackdropConfig,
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
    let (width, height, rgba) = if cfg.target_max_width.is_some() || cfg.target_max_height.is_some()
    {
        let img = RgbaImage::from_raw(width, height, rgba)
            .context("static WebP buffer dimension mismatch")?;
        let scaled = downscale_rgba(img, cfg.target_max_width, cfg.target_max_height);
        let (w, h) = scaled.dimensions();
        (w, h, scaled.into_raw())
    } else {
        (width, height, rgba)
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
                    d, w, h, bytes, cfg,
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

/// Pure single-frame streaming controller for animated GIF and WebP assets.
#[derive(Default)]
pub struct AnimatedBackdropController {
    path: PathBuf,
    config: BackdropConfig,
    state: BackdropState,
    format: Option<BackdropFormat>,
    pause_reasons: BackdropPauseSet,
    stream: Option<ActiveStream>,
    current: Option<DecodedFrame>,
    pub(super) resume_frame_index: usize,
    pub(super) pending_resume_skip: usize,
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
        let (orig_w, orig_h) = buf.dimensions();
        validate_dimensions(orig_w, orig_h, &self.config)?;
        let buf = downscale_rgba(
            buf,
            self.config.target_max_width,
            self.config.target_max_height,
        );
        let (width, height) = buf.dimensions();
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
