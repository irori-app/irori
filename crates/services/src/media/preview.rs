//! Local video and audio playback via ffmpeg (`file,pipe` protocol whitelist),
//! completely separate from [`super::trailer`]'s network-only HTTPS whitelist.
//!
//! Supports three modes:
//! - Video only (decoded to BGRA `pipe:1` at 30 fps, optional embedded audio).
//! - Audio only (`-vn`, used for collection/library music and theme music).
//! - Video + separate theme audio (maps `0:v:0` and `1:a:0`, ignoring the
//!   video's embedded audio track).
//!
//! When resuming from `start > 0`, `-stream_loop -1` is omitted for the first
//! run to avoid ffmpeg versions that loop back to `-ss` instead of `0:00`; the
//! caller receives [`LocalMediaEvent::Ended`] and restarts from zero with
//! looping enabled.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Result, bail};
use irori_core::process::{self, CancellationToken};
use irori_core::settings::{is_audio_extension, is_video_extension};
use once_cell::sync::Lazy;
use parking_lot::RwLock;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::sync::mpsc;

use super::ffmpeg::Ffmpeg;
use super::posters;
use super::trailer::{FPS, Frame, audio_filter, frame_size, push_low_latency_args};
use super::win_audio::GainControl;

const LOCAL_PROTOCOLS: &str = "file,pipe";
const QUEUE: usize = 2;
const MAX_PROBE_CACHE: usize = 256;

/// Request to play a validated local video and/or audio file.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalMediaRequest {
    pub video_path: Option<PathBuf>,
    pub audio_path: Option<PathBuf>,
    /// Target width in physical pixels (ignored when `video_path` is `None`).
    pub width: u32,
    /// Where to start playback (used when resuming collection/library music).
    pub start: Duration,
    /// Linear volume `0.0..=1.0`, or `None` for muted.
    pub volume: Option<f32>,
    /// Loop the single input via `-stream_loop -1` (automatically disabled on
    /// the first pass whenever `start > 0`).
    pub loop_single: bool,
    /// Fade-in duration in milliseconds (typically `600`).
    pub fade_in_ms: u32,
    /// Optional leading silence in milliseconds before fade-in starts.
    pub prewarm_silence_ms: u32,
}

#[derive(Debug)]
pub enum LocalMediaEvent {
    Frame(Frame),
    /// Emitted once when an audio-only stream starts running.
    AudioStarted,
    /// Emitted when a non-looping pass finishes cleanly (e.g. end of a folder
    /// playlist track, or end of a `-ss` resumed pass).
    Ended,
    /// Playback failed before producing frames or audio.
    Failed(String),
}

pub struct LocalMedia {
    pub events: mpsc::Receiver<LocalMediaEvent>,
    pub stop: LocalMediaStop,
    pub gain: GainControl,
}

pub struct LocalMediaStop(CancellationToken);

impl Drop for LocalMediaStop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Cached metadata about a local preview file or audio folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaProbe {
    pub exists: bool,
    pub is_dir: bool,
    pub track_count: usize,
    pub duration: Option<Duration>,
    pub has_audio: bool,
    pub poster_path: Option<PathBuf>,
}

type ProbeKey = (PathBuf, u64, i64);
static PROBE_CACHE: Lazy<RwLock<HashMap<ProbeKey, MediaProbe>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

fn has_valid_ext(path: &Path, video: bool) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        if video {
            is_video_extension(e)
        } else {
            is_audio_extension(e)
        }
    })
}

fn validate_local_path(path: &Path, video: bool) -> Result<()> {
    let raw = path.to_string_lossy();
    if raw.contains("://") && !path.is_absolute() {
        bail!("Local preview media requires a file path");
    }
    if !has_valid_ext(path, video) {
        bail!("Unsupported local media extension");
    }
    Ok(())
}

/// Whether `path` is a supported audio file inside a folder playlist.
pub async fn list_audio_folder(dir: PathBuf) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
        return out;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if has_valid_ext(&path, false)
            && entry
                .file_type()
                .await
                .is_ok_and(|ft| ft.is_file() || ft.is_symlink())
        {
            out.push(path);
        }
    }
    irori_core::util::sort_by(&mut out, |a, b| {
        a.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase()
            .cmp(
                &b.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_ascii_lowercase(),
            )
    });
    out
}

/// Probe a local video, audio file, or audio folder off the UI thread.
pub async fn probe(path: PathBuf) -> MediaProbe {
    let Ok(meta) = tokio::fs::metadata(&path).await else {
        return MediaProbe::default();
    };
    if meta.is_dir() {
        let tracks = list_audio_folder(path).await;
        return MediaProbe {
            exists: true,
            is_dir: true,
            track_count: tracks.len(),
            ..Default::default()
        };
    }
    if !meta.is_file() {
        return MediaProbe::default();
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let key = (path.clone(), meta.len(), mtime);
    if let Some(cached) = PROBE_CACHE.read().get(&key).cloned() {
        return cached;
    }
    let is_video = has_valid_ext(&path, true);
    let is_audio = has_valid_ext(&path, false);
    if !is_video && !is_audio {
        return MediaProbe {
            exists: true,
            ..Default::default()
        };
    }
    let poster_path = if is_video {
        posters::poster(&path).await.ok()
    } else {
        None
    };
    let mut duration = if is_video {
        posters::known_length(&path)
    } else {
        None
    };
    let mut has_audio = is_audio;
    if let Some(ff) = super::ffmpeg::find().await {
        let info = probe_with_ffmpeg(&ff, &path).await;
        if duration.is_none() {
            duration = info.0;
        }
        if is_video {
            has_audio = info.1;
        }
    }
    let result = MediaProbe {
        exists: true,
        is_dir: false,
        track_count: usize::from(is_audio),
        duration,
        has_audio,
        poster_path,
    };
    let mut cache = PROBE_CACHE.write();
    if cache.len() >= MAX_PROBE_CACHE {
        cache.clear();
    }
    cache.insert(key, result.clone());
    result
}

fn file_input(path: &Path) -> OsString {
    let mut s = OsString::from("file:");
    s.push(path);
    s
}

async fn probe_with_ffmpeg(ff: &Ffmpeg, path: &Path) -> (Option<Duration>, bool) {
    let args = [
        OsString::from("-hide_banner"),
        OsString::from("-nostdin"),
        OsString::from("-protocol_whitelist"),
        OsString::from(LOCAL_PROTOCOLS),
        OsString::from("-i"),
        file_input(path),
    ];
    let spec = ff.command(args);
    let Ok(out) = process::run(&spec, process::RunOptions::default()).await else {
        return (None, false);
    };
    let duration = posters::parse_length(&out.stderr);
    let has_audio = out.stderr.lines().any(|l| l.contains("Audio:"));
    (duration, has_audio)
}

#[derive(Debug, Clone, Copy)]
pub(super) enum AudioTarget<'a> {
    #[cfg(any(not(windows), test))]
    Device(&'a str),
    #[cfg(windows)]
    Pcm(&'a str),
}

pub(super) fn build_args(
    req: &LocalMediaRequest,
    size: Option<(u32, u32)>,
    audio: Option<AudioTarget<'_>>,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-re",
        "-protocol_whitelist",
        LOCAL_PROTOCOLS,
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    push_low_latency_args(&mut args, false);
    let loop_now = req.loop_single && req.start.is_zero();
    let separate_audio = req.video_path.is_some()
        && req.audio_path.is_some()
        && req.volume.is_some()
        && audio.is_some();

    if let Some(video) = &req.video_path {
        if loop_now {
            args.extend(["-stream_loop".into(), "-1".into()]);
        }
        if !req.start.is_zero() {
            args.extend([
                "-ss".into(),
                format!("{:.3}", req.start.as_secs_f64()).into(),
            ]);
        }
        args.extend(["-i".into(), file_input(video)]);
        if let Some(audio_path) = req.audio_path.as_ref().filter(|_| separate_audio) {
            args.extend(
                ["-re", "-protocol_whitelist", LOCAL_PROTOCOLS]
                    .into_iter()
                    .map(OsString::from),
            );
            if loop_now {
                args.extend(["-stream_loop".into(), "-1".into()]);
            }
            args.extend(["-i".into(), file_input(audio_path)]);
        }
    } else if let Some(audio_path) = &req.audio_path {
        if loop_now {
            args.extend(["-stream_loop".into(), "-1".into()]);
        }
        if !req.start.is_zero() {
            args.extend([
                "-ss".into(),
                format!("{:.3}", req.start.as_secs_f64()).into(),
            ]);
        }
        args.extend(["-i".into(), file_input(audio_path)]);
    }

    if let Some((w, h)) = size {
        let vf = format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease:flags=bilinear,\
             pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,fps={FPS}"
        );
        args.extend(
            [
                "-map", "0:v:0", "-vf", &vf, "-pix_fmt", "bgra", "-f", "rawvideo", "pipe:1",
            ]
            .into_iter()
            .map(OsString::from),
        );
    } else {
        args.push("-vn".into());
    }

    if let (Some(_vol), Some(target)) = (req.volume, audio) {
        let map = if separate_audio { "1:a:0" } else { "0:a:0" };
        let filter_vol = match target {
            #[cfg(any(not(windows), test))]
            AudioTarget::Device(_) => _vol,
            #[cfg(windows)]
            AudioTarget::Pcm(_) => 1.0,
        };
        let af = audio_filter(filter_vol, req.fade_in_ms, req.prewarm_silence_ms);
        args.extend(
            ["-map", map, "-af", &af, "-ac", "2"]
                .into_iter()
                .map(OsString::from),
        );
        match target {
            #[cfg(any(not(windows), test))]
            AudioTarget::Device(dev) => {
                args.push("-f".into());
                args.push(dev.into());
                args.push(if dev == "pulse" { "Irori" } else { "-" }.into());
            }
            #[cfg(windows)]
            AudioTarget::Pcm(dest) => {
                args.extend(
                    ["-ar", "48000", "-f", "f32le", dest]
                        .into_iter()
                        .map(OsString::from),
                );
            }
        }
    }
    args
}

/// Start playing a local video and/or audio request via `ffmpeg`.
pub async fn play(ffmpeg: Arc<Ffmpeg>, request: LocalMediaRequest) -> Result<LocalMedia> {
    if request.video_path.is_none() && request.audio_path.is_none() {
        bail!("LocalMediaRequest needs video_path or audio_path");
    }
    if let Some(v) = &request.video_path {
        validate_local_path(v, true)?;
        let meta = tokio::fs::metadata(v).await?;
        if !meta.is_file() {
            bail!("Preview video path is not a regular file");
        }
    }
    if let Some(a) = &request.audio_path {
        validate_local_path(a, false)?;
        let meta = tokio::fs::metadata(a).await?;
        if !meta.is_file() {
            bail!("Preview audio path is not a regular file");
        }
    }
    let gain = GainControl::new(request.volume.unwrap_or(0.0));
    let (tx, rx) = mpsc::channel(QUEUE);
    let stop = CancellationToken::new();
    irori_core::task::spawn(run_loop(ffmpeg, request, tx, stop.clone(), gain.clone()));
    Ok(LocalMedia {
        events: rx,
        stop: LocalMediaStop(stop),
        gain,
    })
}

async fn stop_child(child: &mut tokio::process::Child) {
    if let Err(e) = child.start_kill() {
        tracing::debug!("preview ffmpeg start_kill: {e}");
    }
    if let Err(e) = child.wait().await {
        tracing::debug!("preview ffmpeg wait: {e}");
    }
}

async fn run_loop(
    ffmpeg: Arc<Ffmpeg>,
    mut req: LocalMediaRequest,
    tx: mpsc::Sender<LocalMediaEvent>,
    stop: CancellationToken,
    _gain: GainControl,
) {
    let size = req.video_path.as_ref().map(|_| frame_size(req.width));
    loop {
        if stop.is_cancelled() {
            return;
        }
        #[cfg(windows)]
        let pipe_sink = if size.is_some() && req.volume.is_some() {
            super::win_audio::spawn_pipe_sink(_gain.clone(), stop.clone()).ok()
        } else {
            None
        };
        let audio = if req.volume.is_none() {
            None
        } else {
            #[cfg(windows)]
            {
                if size.is_some() {
                    pipe_sink
                        .as_ref()
                        .map(|p| AudioTarget::Pcm(p.path.as_str()))
                } else {
                    Some(AudioTarget::Pcm("pipe:1"))
                }
            }
            #[cfg(not(windows))]
            {
                ffmpeg.audio_output.as_deref().map(AudioTarget::Device)
            }
        };
        if size.is_none() && audio.is_none() {
            tx.send(LocalMediaEvent::Failed("No audio output available".into()))
                .await
                .ok();
            return;
        }
        let args = build_args(&req, size, audio);
        let mut child = match process::spawn_piped(&ffmpeg.command(args)) {
            Ok(c) => c,
            Err(e) => {
                tx.send(LocalMediaEvent::Failed(format!("{e:#}")))
                    .await
                    .ok();
                return;
            }
        };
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
        let mut frames = 0u64;
        if let Some((w, h)) = size {
            let Some(mut stdout) = child.stdout.take() else {
                tx.send(LocalMediaEvent::Failed("ffmpeg gave no output".into()))
                    .await
                    .ok();
                return;
            };
            let frame_len = w as usize * h as usize * 4;
            let mut recycled: Option<Vec<u8>> = None;
            loop {
                let mut bgra = recycled.take().unwrap_or_else(|| vec![0u8; frame_len]);
                tokio::select! {
                    read = stdout.read_exact(&mut bgra) => {
                        if read.is_err() {
                            break;
                        }
                    }
                    _ = stop.cancelled() => {
                        stop_child(&mut child).await;
                        return;
                    }
                }
                let position = req.start + Duration::from_secs_f64(frames as f64 / f64::from(FPS));
                frames += 1;
                let frame = Frame {
                    width: w,
                    height: h,
                    bgra,
                    position,
                };
                match tx.try_send(LocalMediaEvent::Frame(frame)) {
                    Ok(()) => {}
                    Err(mpsc::error::TrySendError::Full(LocalMediaEvent::Frame(dropped))) => {
                        recycled = Some(dropped.bgra);
                    }
                    Err(mpsc::error::TrySendError::Full(_)) => {}
                    Err(mpsc::error::TrySendError::Closed(_)) => {
                        stop_child(&mut child).await;
                        return;
                    }
                }
            }
        } else {
            tx.try_send(LocalMediaEvent::AudioStarted).ok();
            #[cfg(windows)]
            {
                if let Some(stdout) = child.stdout.take()
                    && let Err(e) =
                        super::win_audio::drain_stdout_pcm(stdout, _gain.clone(), stop.clone())
                            .await
                {
                    tracing::debug!("preview win_audio drain ended: {e:#}");
                }
            }
            #[cfg(not(windows))]
            {
                tokio::select! {
                    _ = child.wait() => {}
                    _ = stop.cancelled() => {
                        stop_child(&mut child).await;
                        return;
                    }
                }
            }
        }
        let status = tokio::select! {
            s = child.wait() => s.ok(),
            _ = stop.cancelled() => {
                stop_child(&mut child).await;
                return;
            }
        };
        if stop.is_cancelled() {
            return;
        }
        let error = match stderr {
            Some(t) => t.await.unwrap_or_default(),
            None => String::new(),
        };
        // Silent video fallback: retry once without audio if video had 0 audio streams.
        if size.is_some()
            && frames == 0
            && req.volume.is_some()
            && req.audio_path.is_none()
            && ffmpeg.supports_sound()
        {
            req.volume = None;
            continue;
        }
        if size.is_some() && frames == 0 {
            tx.send(LocalMediaEvent::Failed(error)).await.ok();
            return;
        }
        if size.is_none() && !status.is_some_and(|s| s.success()) {
            tx.send(LocalMediaEvent::Failed(error)).await.ok();
            return;
        }
        tx.send(LocalMediaEvent::Ended).await.ok();
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_remote_urls_and_unknown_extensions() {
        assert!(validate_local_path(Path::new("https://cdn/x.mp4"), true).is_err());
        assert!(validate_local_path(Path::new("/tmp/x.exe"), true).is_err());
        assert!(validate_local_path(Path::new("/tmp/x.mp4"), true).is_ok());
        assert!(validate_local_path(Path::new("/tmp/song.flac"), false).is_ok());
        assert!(validate_local_path(Path::new("/tmp/song.aac"), false).is_ok());
    }

    #[test]
    fn omits_stream_loop_when_resuming_from_offset() {
        let req = LocalMediaRequest {
            video_path: None,
            audio_path: Some("/tmp/wii.mp3".into()),
            width: 0,
            start: Duration::from_secs(42),
            volume: Some(0.4),
            loop_single: true,
            fade_in_ms: 600,
            prewarm_silence_ms: 0,
        };
        let args: Vec<String> = build_args(&req, None, Some(AudioTarget::Device("pulse")))
            .into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!args.contains(&"-stream_loop".into()));
        assert!(args.contains(&"-ss".into()));
        assert!(args.contains(&"-vn".into()));
        assert!(args.iter().any(|a| a.contains("afade=t=in:st=0:d=0.600")));
    }

    #[test]
    fn pairs_video_with_separate_theme_audio_ignoring_embedded() {
        let req = LocalMediaRequest {
            video_path: Some("/tmp/clip.mp4".into()),
            audio_path: Some("/tmp/ost.ogg".into()),
            width: 1280,
            start: Duration::ZERO,
            volume: Some(0.5),
            loop_single: true,
            fade_in_ms: 600,
            prewarm_silence_ms: 0,
        };
        let args: Vec<String> =
            build_args(&req, Some((1280, 720)), Some(AudioTarget::Device("pulse")))
                .into_iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
        assert!(args.contains(&"0:v:0".into()));
        assert!(args.contains(&"1:a:0".into()));
        assert!(!args.contains(&"0:a:0".into()));
        assert!(args.contains(&"-stream_loop".into()));
        assert!(args.contains(&"file:/tmp/clip.mp4".into()));
        assert!(args.contains(&"file:/tmp/ost.ogg".into()));
    }

    #[tokio::test]
    async fn lists_only_audio_files_sorted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("b.mp3"), b"").unwrap();
        std::fs::write(dir.path().join("A.FLAC"), b"").unwrap();
        std::fs::write(dir.path().join("readme.txt"), b"").unwrap();
        std::fs::write(dir.path().join("clip.mp4"), b"").unwrap();
        let list = list_audio_folder(dir.path().to_path_buf()).await;
        let names: Vec<String> = list
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["A.FLAC", "b.mp3"]);
    }
}
