//! PCM audio-only playback engine (`s16le`, 48 kHz, stereo) with Rust-side
//! quadratic fade envelope (`0.8s` fade-in, `0.6s` fade-out, `0.2s` volume
//! glide), lossless pause/resume without restarting `ffmpeg`, and per-platform
//! low-latency output (`ffmpeg` stdin pipe on Linux/macOS; event-driven WASAPI
//! `super::win_audio::PcmSink` on Windows).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::process::{self, CancellationToken};
use irori_core::settings::is_audio_extension;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::sync::{mpsc, watch};

use super::ffmpeg::{self, Ffmpeg};

/// Samples per second, per channel.
pub const RATE: u32 = 48_000;
/// Stereo.
pub const CHANNELS: u16 = 2;
/// Bytes per stereo `s16le` frame.
pub const FRAME_BYTES: usize = CHANNELS as usize * 2;
/// Frames decoded and scaled per chunk (100 ms).
const CHUNK_FRAMES: usize = RATE as usize / 10;
/// Fade durations and volume glide duration.
const FADE_IN: Duration = Duration::from_millis(800);
const FADE_OUT: Duration = Duration::from_millis(600);
const VOLUME_GLIDE: Duration = Duration::from_millis(200);

/// Live playback control sent to an active [`MusicStream`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioControl {
    pub volume: f32,
    pub paused: bool,
}

/// Lifecycle notifications emitted by [`MusicStream`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MusicEvent {
    Started,
    Ended,
    Failed(String),
}

/// Handle to one playing (or paused) audio track. Dropping it cancels playback
/// and triggers a smooth fade-out before the audio output closes.
pub struct MusicStream {
    pub events: mpsc::Receiver<MusicEvent>,
    control: watch::Sender<AudioControl>,
    stop: CancellationToken,
}

impl MusicStream {
    /// Smoothly glide the playback volume to `volume` (`0.0..=1.0`).
    pub fn set_volume(&self, volume: f32) {
        self.control
            .send_modify(|c| c.volume = volume.clamp(0.0, 1.0));
    }

    /// Fade out and freeze decoding (`true`), or resume with fade-in (`false`).
    pub fn set_paused(&self, paused: bool) {
        self.control.send_modify(|c| c.paused = paused);
    }
}

impl Drop for MusicStream {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// Build `ffmpeg` arguments that decode `song` to raw `s16le` stereo 48 kHz PCM
/// on stdout. Only local files are permitted (`-protocol_whitelist file` +
/// `file:` prefix), preventing filenames starting with `-` or remote schemes
/// from being interpreted as flags or URLs.
fn decode_args(song: &Path, start: Duration, loop_single: bool) -> Vec<OsString> {
    let mut input = OsString::from("file:");
    input.push(song);
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-protocol_whitelist",
        "file",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    if loop_single && start.is_zero() {
        args.extend(["-stream_loop".into(), "-1".into()]);
    }
    if !start.is_zero() {
        args.extend(["-ss".into(), format!("{:.3}", start.as_secs_f64()).into()]);
    }
    args.push("-i".into());
    args.push(input);
    let rate = RATE.to_string();
    let channels = CHANNELS.to_string();
    args.extend(
        [
            "-map", "0:a:0", "-vn", "-ac", &channels, "-ar", &rate, "-f", "s16le", "pipe:1",
        ]
        .into_iter()
        .map(OsString::from),
    );
    args
}

/// Quadratic fade and smooth volume glide over stereo `s16le` PCM frames.
#[derive(Debug)]
pub struct Envelope {
    volume: f32,
    target: f32,
    level: f32,
    on: bool,
}

impl Envelope {
    pub(crate) fn new(volume: f32) -> Self {
        let volume = volume.clamp(0.0, 1.0);
        Self {
            volume,
            target: volume,
            level: 0.0,
            on: true,
        }
    }

    fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    fn set_volume(&mut self, volume: f32) {
        self.target = volume.clamp(0.0, 1.0);
    }

    pub(crate) fn silent(&self) -> bool {
        !self.on && self.level <= 0.0
    }

    pub(crate) fn apply(&mut self, samples: &mut [i16]) {
        let rise = 1.0 / frames(FADE_IN);
        let fall = 1.0 / frames(FADE_OUT);
        let glide = 1.0 / frames(VOLUME_GLIDE);
        for frame in samples.chunks_mut(usize::from(CHANNELS)) {
            self.level = if self.on {
                (self.level + rise).min(1.0)
            } else {
                (self.level - fall).max(0.0)
            };
            self.volume += (self.target - self.volume).clamp(-glide, glide);
            let gain = self.volume * self.level * self.level;
            for sample in frame {
                *sample = scaled(*sample, gain);
            }
        }
    }
}

fn frames(duration: Duration) -> f32 {
    (duration.as_secs_f32() * RATE as f32).max(1.0)
}

fn scaled(sample: i16, gain: f32) -> i16 {
    (f32::from(sample) * gain).round() as i16
}

/// Parse little-endian 16-bit samples from `bytes`, ignoring any trailing odd byte.
fn samples(bytes: &[u8]) -> Vec<i16> {
    let (pairs, _) = bytes.as_chunks::<2>();
    pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect()
}

/// Start playing `track` through the PCM envelope engine on `rt`, safe to call
/// from any thread (including the GPUI UI thread outside a Tokio runtime).
pub(crate) fn play_on(
    rt: &tokio::runtime::Handle,
    track: PathBuf,
    start: Duration,
    loop_single: bool,
    volume: f32,
    paused: bool,
) -> MusicStream {
    let initial = AudioControl {
        volume: volume.clamp(0.0, 1.0),
        paused,
    };
    let (ctrl_tx, ctrl_rx) = watch::channel(initial);
    let (ev_tx, ev_rx) = mpsc::channel(4);
    let stop = CancellationToken::new();
    let task_stop = stop.clone();
    irori_core::task::spawn_on(rt, async move {
        if let Err(e) =
            run_track(track, start, loop_single, ctrl_rx, task_stop, ev_tx.clone()).await
        {
            ev_tx.send(MusicEvent::Failed(format!("{e:#}"))).await.ok();
        }
    });
    MusicStream {
        events: ev_rx,
        control: ctrl_tx,
        stop,
    }
}

fn validate_audio_path(path: &Path) -> Result<()> {
    let raw = path.to_string_lossy();
    if raw.contains("://") && !path.is_absolute() {
        bail!("Local music requires a file path");
    }
    let ok = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(is_audio_extension);
    if !ok {
        bail!("Unsupported audio extension");
    }
    Ok(())
}

struct Session {
    envelope: Envelope,
    control: watch::Receiver<AudioControl>,
    stop: CancellationToken,
    stopping: bool,
}

impl Session {
    fn apply_control(&mut self) {
        let c = *self.control.borrow_and_update();
        self.envelope.set_volume(c.volume);
        if !self.stopping {
            self.envelope.set_on(!c.paused);
        }
    }

    fn begin_stopping(&mut self) {
        self.stopping = true;
        self.envelope.set_on(false);
    }

    async fn wait_while_paused(&mut self) {
        tokio::select! {
            changed = self.control.changed() => match changed {
                Ok(()) => self.apply_control(),
                Err(_) => self.begin_stopping(),
            },
            () = self.stop.cancelled() => self.begin_stopping(),
        }
    }
}

async fn run_track(
    track: PathBuf,
    start: Duration,
    loop_single: bool,
    control: watch::Receiver<AudioControl>,
    stop: CancellationToken,
    events: mpsc::Sender<MusicEvent>,
) -> Result<()> {
    validate_audio_path(&track)?;
    let meta = tokio::fs::metadata(&track).await?;
    if !meta.is_file() {
        bail!("Music path is not a regular file");
    }
    if stop.is_cancelled() {
        return Ok(());
    }
    let ffmpeg: Arc<Ffmpeg> = ffmpeg::find()
        .await
        .context("Music playback needs ffmpeg, which isn't installed")?;
    if stop.is_cancelled() {
        return Ok(());
    }
    let mut output = out::Output::open(&ffmpeg).await?;
    let initial = *control.borrow();
    let mut session = Session {
        envelope: Envelope::new(initial.volume),
        control,
        stop,
        stopping: false,
    };
    session.apply_control();

    let mut decoder =
        process::spawn_piped(&ffmpeg.command(decode_args(&track, start, loop_single)))?;
    let Some(mut stdout) = decoder.stdout.take() else {
        bail!("ffmpeg gave no audio output");
    };
    if let Some(stderr) = decoder.stderr.take() {
        irori_core::task::spawn(log_errors(stderr, "decoding"));
    }

    let mut buf = vec![0u8; CHUNK_FRAMES * FRAME_BYTES];
    let mut pending: Vec<u8> = Vec::with_capacity(buf.len() + FRAME_BYTES);
    let mut played = 0usize;
    let mut started_sent = false;
    let mut stopped_early = false;

    loop {
        if session.envelope.silent() {
            if session.stopping {
                decoder.start_kill().ok();
                decoder.wait().await.ok();
                stopped_early = true;
                break;
            }
            session.wait_while_paused().await;
            continue;
        }
        let read = tokio::select! {
            read = stdout.read(&mut buf) => read?,
            changed = session.control.changed(), if !session.stopping => {
                match changed {
                    Ok(()) => session.apply_control(),
                    Err(_) => session.begin_stopping(),
                }
                continue;
            }
            () = session.stop.cancelled(), if !session.stopping => {
                session.begin_stopping();
                continue;
            }
        };
        if read == 0 {
            decoder.wait().await.ok();
            break;
        }
        pending.extend_from_slice(buf.get(..read).unwrap_or_default());
        let whole = pending.len() - pending.len() % FRAME_BYTES;
        if whole == 0 {
            continue;
        }
        let mut chunk = samples(pending.get(..whole).unwrap_or_default());
        pending.drain(..whole);
        session.envelope.apply(&mut chunk);
        if !started_sent {
            started_sent = true;
            events.try_send(MusicEvent::Started).ok();
        }
        played += chunk.len();
        output.write(chunk).await?;
    }

    output.finish().await;
    if !stopped_early {
        if played == 0 {
            bail!("ffmpeg found no audio in {}", track.display());
        }
        events.send(MusicEvent::Ended).await.ok();
    }
    Ok(())
}

async fn log_errors(stderr: impl tokio::io::AsyncRead + Unpin, what: &str) {
    let mut last = String::new();
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if !line.trim().is_empty() {
            last = line;
        }
    }
    if !last.is_empty() {
        tracing::warn!("music_pcm: ffmpeg {what}: {last}");
    }
}

/// Arguments for the Linux/macOS `ffmpeg` stdin audio sink.
#[cfg(any(not(windows), test))]
fn output_play_args(device: &str) -> Vec<OsString> {
    const PULSE_BUFFER_MS: &str = "200";
    let rate = RATE.to_string();
    let channels = CHANNELS.to_string();
    let target = match device {
        "pulse" => "Irori",
        "alsa" => "default",
        _ => "-",
    };
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "s16le",
        "-ar",
        &rate,
        "-ac",
        &channels,
        "-i",
        "pipe:0",
    ]
    .into_iter()
    .map(OsString::from)
    .collect();
    if device == "pulse" {
        args.extend(["-buffer_duration".into(), PULSE_BUFFER_MS.into()]);
    }
    args.extend(["-f".into(), device.into(), target.into()]);
    args
}

#[cfg(not(windows))]
mod out {
    use std::time::Duration;

    use anyhow::{Context as _, Result, bail};
    use irori_core::process;
    use tokio::io::AsyncWriteExt as _;
    use tokio::process::{Child, ChildStdin};

    use super::{CHANNELS, RATE, log_errors, output_play_args};
    use crate::media::ffmpeg::Ffmpeg;

    const FINISH_TIMEOUT: Duration = Duration::from_secs(3);
    const SILENT_TAIL: Duration = Duration::from_millis(300);

    pub(super) struct Output {
        child: Child,
        stdin: ChildStdin,
    }

    impl Output {
        pub(super) async fn open(ffmpeg: &Ffmpeg) -> Result<Self> {
            let Some(device) = ffmpeg.audio_output.as_deref() else {
                bail!("this ffmpeg can't play sound (no PulseAudio, ALSA, or AudioToolbox output)");
            };
            let mut child = process::spawn_fed(&ffmpeg.command(output_play_args(device)))?;
            let stdin = child.stdin.take().context("ffmpeg took no audio input")?;
            if let Some(stderr) = child.stderr.take() {
                irori_core::task::spawn(log_errors(stderr, "playing"));
            }
            Ok(Self { child, stdin })
        }

        pub(super) async fn write(&mut self, samples: Vec<i16>) -> Result<()> {
            let mut bytes = Vec::with_capacity(samples.len() * 2);
            for s in samples {
                bytes.extend_from_slice(&s.to_le_bytes());
            }
            self.stdin
                .write_all(&bytes)
                .await
                .context("the sound output stopped")
        }

        pub(super) async fn finish(mut self) {
            let silence =
                RATE as usize * usize::from(CHANNELS) * SILENT_TAIL.as_millis() as usize / 1000;
            self.write(vec![0; silence]).await.ok();
            let Self { mut child, stdin } = self;
            drop(stdin);
            if tokio::time::timeout(FINISH_TIMEOUT, child.wait())
                .await
                .is_err()
            {
                child.kill().await.ok();
            }
        }
    }
}

#[cfg(windows)]
mod out {
    use anyhow::Result;

    use crate::media::ffmpeg::Ffmpeg;
    use crate::media::win_audio::PcmSink;

    pub(super) struct Output(PcmSink);

    impl Output {
        pub(super) async fn open(_ffmpeg: &Ffmpeg) -> Result<Self> {
            Ok(Self(PcmSink::open().await?))
        }

        pub(super) async fn write(&mut self, samples: Vec<i16>) -> Result<()> {
            self.0.write(samples).await
        }

        pub(super) async fn finish(self) {
            self.0.finish().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: i16 = 10_000;

    fn run_frames(envelope: &mut Envelope, count: usize) -> Vec<i16> {
        let mut out = vec![LOUD; count * usize::from(CHANNELS)];
        envelope.apply(&mut out);
        out
    }

    fn fade_in_frames() -> usize {
        frames(FADE_IN) as usize
    }

    #[test]
    fn songs_fade_in_to_the_volume_chosen() {
        let mut envelope = Envelope::new(0.5);
        let start = run_frames(&mut envelope, 1);
        assert!(start[0] < 10, "starts near silence: {}", start[0]);
        let rest = run_frames(&mut envelope, fade_in_frames());
        assert_eq!(rest.last(), Some(&(LOUD / 2)));
        assert!(rest.iter().all(|s| *s <= LOUD / 2));
        assert!(rest.chunks(2).all(|f| f[0] == f[1]));
    }

    #[test]
    fn a_pause_fades_to_silence_and_resuming_fades_back() {
        let mut envelope = Envelope::new(1.0);
        run_frames(&mut envelope, fade_in_frames() + 10);
        envelope.set_on(false);
        assert!(!envelope.silent());
        let out = run_frames(&mut envelope, frames(FADE_OUT) as usize + 1);
        assert_eq!(out.last(), Some(&0));
        assert!(envelope.silent());
        envelope.set_on(true);
        assert!(!envelope.silent());
        let back = run_frames(&mut envelope, fade_in_frames() + 1);
        assert!(back[0] < 10 && back.last() == Some(&LOUD));
    }

    #[test]
    fn stopping_during_the_fade_in_goes_down_from_where_it_was() {
        let mut envelope = Envelope::new(1.0);
        let up = run_frames(&mut envelope, 100);
        envelope.set_on(false);
        let down = run_frames(&mut envelope, 1);
        assert!(down[0] <= up[up.len() - 1]);
    }

    #[test]
    fn a_new_volume_glides_in_without_a_jump() {
        let mut envelope = Envelope::new(1.0);
        run_frames(&mut envelope, fade_in_frames() + 1);
        envelope.set_volume(0.2);
        let gliding = run_frames(&mut envelope, frames(VOLUME_GLIDE) as usize + 1);
        let steps: Vec<i16> = gliding.chunks(2).map(|f| f[0]).collect();
        assert!(steps.windows(2).all(|w| w[0] - w[1] <= 2));
        assert_eq!(steps.last(), Some(&(LOUD / 5)));
    }

    #[test]
    fn samples_are_read_little_endian_whole_only() {
        assert_eq!(samples(&[0x34, 0x12, 0xff, 0xff, 0x01]), [0x1234, -1]);
    }

    #[test]
    fn ffmpeg_reads_only_the_local_file_and_writes_raw_stereo() {
        let args: Vec<String> = decode_args(Path::new("/music/-a song.mp3"), Duration::ZERO, true)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let input = args.iter().position(|a| a == "-i").unwrap();
        assert_eq!(args[input + 1], "file:/music/-a song.mp3");
        assert!(args.contains(&"-stream_loop".into()));
        let wl = args
            .iter()
            .position(|a| a == "-protocol_whitelist")
            .unwrap();
        assert_eq!(args[wl + 1], "file");
        assert_eq!(
            &args[args.len() - 7..],
            ["-ac", "2", "-ar", "48000", "-f", "s16le", "pipe:1"]
        );
    }

    #[test]
    fn decode_args_uses_seek_and_omits_loop_when_resuming() {
        let args: Vec<String> = decode_args(
            Path::new("/music/theme.flac"),
            Duration::from_secs(12),
            true,
        )
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
        assert!(!args.contains(&"-stream_loop".into()));
        assert!(args.contains(&"-ss".into()));
    }

    #[test]
    fn plays_raw_stereo_from_stdin_on_each_output() {
        let args = |device| -> Vec<String> {
            output_play_args(device)
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let pulse = args("pulse");
        assert_eq!(
            &pulse[3..11],
            ["-f", "s16le", "-ar", "48000", "-ac", "2", "-i", "pipe:0"]
        );
        assert_eq!(
            &pulse[11..],
            ["-buffer_duration", "200", "-f", "pulse", "Irori"]
        );
        assert_eq!(&args("alsa")[11..], ["-f", "alsa", "default"]);
        assert_eq!(&args("audiotoolbox")[11..], ["-f", "audiotoolbox", "-"]);
    }

    #[test]
    fn play_on_works_from_non_tokio_ui_thread() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // Calling `play_on` outside `rt.enter()` must not panic with "no reactor running".
        let mut stream = play_on(
            rt.handle(),
            PathBuf::from("/nonexistent/song.mp3"),
            Duration::ZERO,
            false,
            0.5,
            false,
        );
        let ev = rt.block_on(stream.events.recv());
        assert!(matches!(ev, Some(MusicEvent::Failed(_))));
    }
}
