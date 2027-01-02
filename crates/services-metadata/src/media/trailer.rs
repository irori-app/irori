//! Trailers played through the computer's ffmpeg (`super::ffmpeg`): it
//! reads the store's file or stream at its own pace (`-re`), scales each
//! frame to the size the page draws it at, and writes raw BGRA frames to a
//! pipe, which [`Trailer`] hands to the game page. With sound on, the same
//! ffmpeg plays it through the system's sound output; ffmpeg has none on
//! Windows, where it writes PCM to a named pipe that Irori plays.
//!
//! Nothing runs unless a trailer plays: pausing, hiding the page or
//! dropping the [`Trailer`] ends ffmpeg, and playing again starts a new one
//! at the position reached. A trailer that ends starts over, so it loops.
//! Frames the page hasn't drawn yet are dropped rather than queued, so a
//! busy window never makes the trailer fall behind.

use std::ffi::OsString;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll};
use std::time::Duration;

use anyhow::{Result, bail};
use irori_core::CancellationToken;
use irori_core_io::process;
use tokio::io::{
    AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWriteExt as _, BufReader, ReadBuf,
};
use tokio::sync::{mpsc, watch};

use super::ffmpeg::Ffmpeg;

/// Frames a second the page draws a trailer at; trailers made at 60 are
/// halved, which costs half the copying and reads the same at that size.
pub const FPS: u32 = 30;
/// Widest a trailer or preview is decoded at, in pixels (1080p in 16:9).
pub const MAX_WIDTH: u32 = 1920;
/// Narrowest, so a tiny stage still gets a picture worth scaling.
const MIN_WIDTH: u32 = 320;
/// Read buffer over `ffmpeg`'s stdout pipe to cut per-frame `read()` syscalls.
const STDOUT_BUF_BYTES: usize = 256 * 1024;

enum PipeStdout {
    Child(tokio::process::ChildStdout),
    #[cfg(windows)]
    Large(tokio::fs::File),
}

impl AsyncRead for PipeStdout {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Child(s) => Pin::new(s).poll_read(cx, buf),
            #[cfg(windows)]
            Self::Large(f) => Pin::new(f).poll_read(cx, buf),
        }
    }
}

/// How many frames may wait for the page.
const QUEUE: usize = 4;

/// What to play.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrailerRequest {
    /// The `https` file or stream address.
    pub url: String,
    /// Optional separate `https` audio stream (used for DASH streams like YouTube).
    pub audio_url: Option<String>,
    /// Width the page draws the trailer at, in pixels.
    pub width: u32,
    /// Where to start.
    pub start: Duration,
    /// Sound volume from 0 to 1, or `None` for muted.
    pub volume: Option<f32>,
    /// Optional audio fade-in duration in milliseconds.
    pub fade_in_ms: u32,
    /// Optional leading silence in milliseconds (used to pre-warm unmuted
    /// remote previews on Linux/macOS without restarting ffmpeg).
    pub prewarm_silence_ms: u32,
    /// Optional interactive playback rate (`0.5..=2.0`) for article videos:
    /// enables live pause/volume controls via stdin and stops at end of stream
    /// instead of looping.
    pub speed: Option<f32>,
}

/// One frame, BGRA, `width × height`, top row first.
#[derive(Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    /// Where in the trailer it is.
    pub position: Duration,
}

/// What a playing trailer reports.
#[derive(Debug)]
pub enum TrailerEvent {
    Frame(Frame),
    /// It couldn't be played (the stream failed before its first frame).
    Failed(String),
}

/// A trailer playing: its frames, and what stops it. Dropping `stop` (or
/// the whole trailer) ends ffmpeg.
pub struct Trailer {
    pub events: mpsc::Receiver<TrailerEvent>,
    pub stop: TrailerStop,
}

/// Ends the trailer's ffmpeg when dropped, and adjusts interactive playback
/// state (pause and live volume) for article videos.
pub struct TrailerStop(CancellationToken, watch::Sender<(bool, f32)>);

impl TrailerStop {
    /// Pause or resume decoding via stdout pipe backpressure.
    pub fn pause(&self, paused: bool) {
        self.1.send_modify(|state| state.0 = paused);
    }

    /// Update live playback volume (`0.0..=1.0`) through ffmpeg's interactive stdin.
    pub fn volume(&self, level: f32) {
        if level.is_finite() {
            self.1.send_modify(|state| state.1 = level.clamp(0.0, 1.0));
        }
    }
}

struct Playback {
    controls: watch::Receiver<(bool, f32)>,
    stop: CancellationToken,
}

impl Drop for TrailerStop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// The frame size for a stage `width` wide: even, 16:9, within bounds.
pub(crate) fn frame_size(width: u32) -> (u32, u32) {
    let w = width.clamp(MIN_WIDTH, MAX_WIDTH) & !1;
    let h = (w * 9 / 16) & !1;
    (w, h)
}

/// ffmpeg's arguments for `request` decoded at `width × height`, with
/// sound through `audio` (an output device) when the request has a volume.
/// Only network protocols are allowed, so an address from a store page
/// can't make ffmpeg read a file of this computer.
#[cfg(test)]
fn trailer_args(request: &TrailerRequest, size: (u32, u32), audio: Option<&str>) -> Vec<OsString> {
    args_with(request, size, audio, PROTOCOLS, false, false, None)
}

/// The protocols ffmpeg may use for a trailer: HTTPS and what HLS and DASH
/// streams need under it.
const PROTOCOLS: &str = "https,tls,tcp,crypto";
/// Protocols for our authenticated `127.0.0.1` loopback HLS proxy (Rust owns
/// all outbound HTTPS with online-mode enforcement).
const LOCAL_HLS_PROTOCOLS: &str = "http,tcp";

pub(super) fn push_low_latency_args(args: &mut Vec<OsString>, is_network: bool) {
    push_low_latency_args_mode(args, is_network, false);
}

fn push_low_latency_args_mode(args: &mut Vec<OsString>, is_network: bool, tight_probe: bool) {
    let probesize = if tight_probe { "65536" } else { "262144" };
    let analyzeduration = if tight_probe { "100000" } else { "500000" };
    args.extend(
        [
            "-fflags",
            "+fastseek",
            "-flags",
            "low_delay",
            "-probesize",
            probesize,
            "-analyzeduration",
            analyzeduration,
        ]
        .into_iter()
        .map(OsString::from),
    );
    if is_network {
        args.extend(
            ["-http_persistent", "1", "-multiple_requests", "1"]
                .into_iter()
                .map(OsString::from),
        );
    }
}

pub(super) fn audio_filter(volume: f32, fade_in_ms: u32, prewarm_silence_ms: u32) -> String {
    let v = volume.clamp(0.0, 1.0);
    if prewarm_silence_ms > 0 {
        let s = f64::from(prewarm_silence_ms) / 1000.0;
        let d = f64::from(fade_in_ms.max(100)) / 1000.0;
        format!("volume=0:enable='lt(t,{s:.3})',afade=t=in:st={s:.3}:d={d:.3},volume={v:.2}")
    } else if fade_in_ms > 0 {
        let d = f64::from(fade_in_ms) / 1000.0;
        format!("afade=t=in:st=0:d={d:.3},volume={v:.2}")
    } else {
        format!("volume={v:.2}")
    }
}

/// Raw sound into the Windows sink's named pipe. The pipe exists before
/// ffmpeg starts, and without `-y` ffmpeg takes it for a file it must not
/// overwrite and exits.
pub(super) fn push_pcm_pipe_args(args: &mut Vec<OsString>, pipe: &str) {
    args.extend(["-ar", "48000", "-f", "f32le", "-y", pipe].map(OsString::from));
}

fn push_pacing_args(args: &mut Vec<OsString>, supports_readrate: bool, speed: Option<f32>) {
    if let Some(rate) = speed {
        args.extend(["-readrate".into(), rate.to_string().into()]);
        if supports_readrate {
            args.extend(["-readrate_initial_burst".into(), "0.1".into()]);
        }
    } else if supports_readrate {
        args.extend(
            ["-readrate", "1", "-readrate_initial_burst", "0.1"]
                .into_iter()
                .map(OsString::from),
        );
    } else {
        args.push("-re".into());
    }
}

fn args_with(
    request: &TrailerRequest,
    (width, height): (u32, u32),
    audio: Option<&str>,
    protocols: &str,
    tight_probe: bool,
    supports_readrate: bool,
    source_size: Option<(u32, u32)>,
) -> Vec<OsString> {
    let is_network = protocols.contains("http");
    let interactive = request.speed.is_some();
    let mut args: Vec<OsString> = [
        "-hide_banner",
        if interactive { "-stdin" } else { "-nostdin" },
        "-loglevel",
        "error",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    push_pacing_args(&mut args, supports_readrate, request.speed);
    args.extend(["-protocol_whitelist".into(), protocols.into()]);
    push_low_latency_args_mode(&mut args, is_network, tight_probe);
    if !request.start.is_zero() {
        args.extend([
            "-ss".into(),
            format!("{:.3}", request.start.as_secs_f64()).into(),
        ]);
    }
    args.extend([
        "-threads".into(),
        "2".into(),
        "-i".into(),
        request.url.clone().into(),
    ]);
    let separate_audio = request.volume.and(audio).and(request.audio_url.as_deref());
    if let Some(audio_url) = separate_audio {
        push_pacing_args(&mut args, supports_readrate, request.speed);
        args.extend(["-protocol_whitelist".into(), protocols.into()]);
        push_low_latency_args_mode(&mut args, is_network, tight_probe);
        if !request.start.is_zero() {
            args.extend([
                "-ss".into(),
                format!("{:.3}", request.start.as_secs_f64()).into(),
            ]);
        }
        args.extend(["-i".into(), audio_url.into()]);
    }
    let time_scale = request
        .speed
        .filter(|s| (*s - 1.0).abs() > f32::EPSILON)
        .map_or_else(String::new, |s| format!("setpts=(PTS-STARTPTS)/{s},"));
    // Skip scale/pad on native resolution match; otherwise drop extra frames
    // (e.g. 60 fps -> 30 fps) before scaling.
    let video = if source_size == Some((width, height)) {
        format!("{time_scale}fps={FPS}")
    } else {
        format!(
            "{time_scale}fps={FPS},scale={width}:{height}:force_original_aspect_ratio=decrease:flags=fast_bilinear,\
             pad={width}:{height}:(ow-iw)/2:(oh-ih)/2"
        )
    };
    args.extend(
        [
            "-map", "0:v:0", "-vf", &video, "-pix_fmt", "bgra", "-f", "rawvideo", "pipe:1",
        ]
        .into_iter()
        .map(OsString::from),
    );
    if let (Some(volume), Some(device)) = (request.volume, audio) {
        let is_pcm = device.starts_with(r"\\.\pipe\");
        let mut af = audio_filter(
            if is_pcm && !interactive { 1.0 } else { volume },
            request.fade_in_ms,
            request.prewarm_silence_ms,
        );
        if let Some(rate) = request.speed
            && (rate - 1.0).abs() > f32::EPSILON
        {
            af.push_str(&format!(",atempo={rate}"));
        }
        let audio_map = if separate_audio.is_some() {
            "1:a:0"
        } else {
            "0:a:0"
        };
        args.extend(
            ["-map", audio_map, "-af", &af, "-ac", "2"]
                .into_iter()
                .map(OsString::from),
        );
        if is_pcm {
            push_pcm_pipe_args(&mut args, device);
        } else {
            args.extend(["-f".into(), device.into()]);
            // PulseAudio names the stream after the "file"; AudioToolbox wants `-`.
            args.push(if device == "pulse" { "Irori" } else { "-" }.into());
        }
    }
    args
}

/// Start playing `request` with `ffmpeg`. Must run inside the backend's
/// runtime.
pub(crate) fn play(ffmpeg: Arc<Ffmpeg>, request: TrailerRequest) -> Result<Trailer> {
    if let Some(rate) = request.speed
        && !(0.5..=2.0).contains(&rate)
    {
        bail!("invalid playback rate");
    }
    if !request.url.starts_with("https://")
        || request
            .audio_url
            .as_deref()
            .is_some_and(|u| !u.starts_with("https://"))
    {
        bail!("Trailers play only from secure addresses");
    }
    Ok(start(ffmpeg, request, PROTOCOLS))
}

fn start(ffmpeg: Arc<Ffmpeg>, request: TrailerRequest, protocols: &'static str) -> Trailer {
    let (tx, rx) = mpsc::channel(QUEUE);
    let stop = CancellationToken::new();
    let (controls_tx, controls_rx) = watch::channel((false, request.volume.unwrap_or_default()));
    let state = Playback {
        controls: controls_rx,
        stop: stop.clone(),
    };
    irori_core::task::spawn(run(ffmpeg, request, protocols, tx, state));
    Trailer {
        events: rx,
        stop: TrailerStop(stop, controls_tx),
    }
}

/// How one run of ffmpeg ended.
enum RunEnd {
    /// It played to the end after `frames` frames.
    Ended {
        frames: u64,
        error: String,
    },
    Stopped,
}

async fn run(
    ffmpeg: Arc<Ffmpeg>,
    mut request: TrailerRequest,
    protocols: &'static str,
    tx: mpsc::Sender<TrailerEvent>,
    mut state: Playback,
) {
    let size = frame_size(request.width);
    let mut saved_volume: Option<f32> = None;
    loop {
        let end = match run_once(&ffmpeg, &request, size, protocols, &tx, &mut state).await {
            Ok(end) => end,
            Err(e) => RunEnd::Ended {
                frames: 0,
                error: format!("{e:#}"),
            },
        };
        match end {
            RunEnd::Stopped => return,
            RunEnd::Ended { frames: 0, error } => {
                // Some trailers have no sound to play: try once without,
                // keeping `start` intact.
                if request.volume.is_some() && ffmpeg.supports_sound() {
                    tracing::info!("trailer sound failed, playing without it: {error}");
                    saved_volume = request.volume.take();
                    continue;
                }
                // Clips shorter than the initial skip offset decode zero frames
                // even when muted: retry from 0s and restore the original volume.
                if !request.start.is_zero() {
                    request.start = Duration::ZERO;
                    request.volume = saved_volume.take();
                    continue;
                }
                tracing::warn!("trailer playback failed: {error}");
                let _ = tx.send(TrailerEvent::Failed(error)).await;
                return;
            }
            // Interactive article videos stop at the end; trailers loop.
            RunEnd::Ended { .. } if request.speed.is_some() => return,
            RunEnd::Ended { .. } => {
                saved_volume = None;
                request.start = Duration::ZERO;
            }
        }
    }
}

async fn run_once(
    ffmpeg: &Ffmpeg,
    request: &TrailerRequest,
    (width, height): (u32, u32),
    protocols: &str,
    tx: &mpsc::Sender<TrailerEvent>,
    state: &mut Playback,
) -> Result<RunEnd> {
    let interactive = request.speed.is_some();
    #[cfg(windows)]
    let _pipe_sink = request.volume.and_then(|v| {
        let gain = super::win_audio::GainControl::new(if interactive { 1.0 } else { v });
        super::win_audio::spawn_pipe_sink(gain, state.stop.clone()).ok()
    });
    #[cfg(windows)]
    let audio = _pipe_sink.as_ref().map(|p| p.path.as_str());
    #[cfg(not(windows))]
    let audio = ffmpeg.audio_output.as_deref();

    let want_audio = request.volume.is_some() && audio.is_some();
    let prepared = if protocols == PROTOCOLS && irori_media_hls::is_hls_url(&request.url) {
        tokio::select! {
            p = irori_media_hls::prepare_pair(
                &request.url,
                request.audio_url.as_deref(),
                width,
                request.start,
                want_audio,
            ) => p,
            _ = state.stop.cancelled() => return Ok(RunEnd::Stopped),
        }
    } else {
        None
    };

    let (effective_req, effective_protocols, tight_probe, source_size) = if let Some(hls) = prepared
    {
        let mut r = request.clone();
        r.url = hls.video_url;
        r.audio_url = hls.audio_url;
        r.start = hls.rem_start;
        (r, LOCAL_HLS_PROTOCOLS, true, hls.source_size)
    } else {
        (request.clone(), protocols, false, None)
    };

    let args = args_with(
        &effective_req,
        (width, height),
        audio,
        effective_protocols,
        tight_probe,
        ffmpeg.supports_readrate,
        source_size,
    );
    #[cfg(windows)]
    let (mut child, stdout_pipe) =
        match irori_platform::pipe::large_stdout_pipe(irori_platform::pipe::VIDEO_PIPE_BYTES) {
            Ok((reader, writer)) => {
                let child =
                    process::spawn_with_pipes(&ffmpeg.command(args), interactive, Some(writer))?;
                (child, PipeStdout::Large(tokio::fs::File::from_std(reader)))
            }
            Err(err) => {
                tracing::debug!("large Windows stdout pipe unavailable, using default: {err}");
                let mut child =
                    process::spawn_with_pipes(&ffmpeg.command(args), interactive, None)?;
                let Some(stdout) = child.stdout.take() else {
                    bail!("ffmpeg gave no output");
                };
                (child, PipeStdout::Child(stdout))
            }
        };
    #[cfg(not(windows))]
    let (mut child, stdout_pipe) = {
        let mut child = process::spawn_with_pipes(&ffmpeg.command(args), interactive, None)?;
        let Some(stdout) = child.stdout.take() else {
            bail!("ffmpeg gave no output");
        };
        process::tune_pipe_size(&stdout, irori_platform::pipe::VIDEO_PIPE_BYTES as i32);
        (child, PipeStdout::Child(stdout))
    };
    let mut volume = request.volume.unwrap_or_default();
    let mut stdout = BufReader::with_capacity(STDOUT_BUF_BYTES, stdout_pipe);
    // The last thing ffmpeg complained about, for the page to say.
    let stderr = child.stderr.take().map(|err| {
        irori_core::task::spawn(async move {
            let mut last = String::new();
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.trim().is_empty() {
                    last = line;
                }
            }
            last
        })
    });
    let frame_len = width as usize * height as usize * 4;
    let mut frames = 0u64;
    let mut recycled: Option<Vec<u8>> = None;
    loop {
        // Stop consuming stdout while paused. The bounded pipe backpressures
        // FFmpeg without closing the stream or discarding a partial frame.
        loop {
            let (paused, level) = *state.controls.borrow_and_update();
            if level != volume
                && let Some(input) = child.stdin.as_mut()
            {
                volume = level;
                let command = format!("cvolume -1 volume {level:.3}\n");
                if input.write_all(command.as_bytes()).await.is_err() {
                    child.stdin = None;
                }
            }
            if !paused {
                break;
            }
            tokio::select! {
                _ = state.stop.cancelled() => return Ok(RunEnd::Stopped),
                changed = state.controls.changed() => {
                    if changed.is_err() {
                        return Ok(RunEnd::Stopped);
                    }
                }
            }
        }
        let mut bgra = recycled.take().unwrap_or_else(|| vec![0u8; frame_len]);
        tokio::select! {
            read = stdout.read_exact(&mut bgra) => {
                if read.is_err() {
                    break;
                }
            }
            _ = state.stop.cancelled() => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Ok(RunEnd::Stopped);
            }
        }
        let position = request.start
            + Duration::from_secs_f64(
                frames as f64 * f64::from(request.speed.unwrap_or(1.0)) / f64::from(FPS),
            );
        frames += 1;
        let frame = Frame {
            width,
            height,
            bgra,
            position,
        };
        match tx.try_send(TrailerEvent::Frame(frame)) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(TrailerEvent::Frame(dropped))) => {
                recycled = Some(dropped.bgra);
            }
            Err(mpsc::error::TrySendError::Full(_)) => {}
            // The page let go of the trailer.
            Err(mpsc::error::TrySendError::Closed(_)) => {
                let _ = child.start_kill();
                let _ = child.wait().await;
                return Ok(RunEnd::Stopped);
            }
        }
    }
    let _ = child.wait().await;
    let error = match stderr {
        Some(task) => task.await.unwrap_or_default(),
        None => String::new(),
    };
    Ok(RunEnd::Ended { frames, error })
}

#[cfg(test)]
#[path = "trailer_tests.rs"]
mod tests;
