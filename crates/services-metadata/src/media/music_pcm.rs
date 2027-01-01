//! PCM audio-only playback engine (`s16le`, 48 kHz, stereo) with Rust-side
//! quadratic fade envelope (`0.8s` fade-in, `0.25s` fade-out, `0.1s` volume
//! glide), lossless pause/resume without restarting `ffmpeg`, and per-platform
//! low-latency output (`ffmpeg` stdin pipe on Linux/macOS; event-driven WASAPI
//! `super::win_audio::PcmSink` on Windows).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use irori_core::CancellationToken;
use irori_core_io::process;
use irori_settings_schema::settings::is_audio_extension;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::runtime::RuntimeFlavor;
use tokio::sync::{mpsc, watch};

use super::ffmpeg::{self, Ffmpeg};

pub const RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;
pub const FRAME_BYTES: usize = CHANNELS as usize * 2;
const CHUNK_FRAMES: usize = RATE as usize / 50;
const FADE_IN: Duration = Duration::from_millis(800);
const FADE_OUT: Duration = Duration::from_millis(250);
const VOLUME_GLIDE: Duration = Duration::from_millis(100);
const IMMEDIATE_STOP_WAIT: Duration = Duration::from_millis(250);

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

/// Handle to one playing (or paused) audio track. Dropping triggers a 0.25 s
/// fade-out; [`Self::stop_immediate`] and [`Self::stop_immediate_async`] abort
/// with zero fade-out so OS handles release cleanly.
pub struct MusicStream {
    pub events: mpsc::Receiver<MusicEvent>,
    control: watch::Sender<AudioControl>,
    stop: CancellationToken,
    immediate_stop: CancellationToken,
    finished: Arc<(Mutex<bool>, Condvar)>,
    finished_watch: watch::Receiver<bool>,
    wait_on_immediate_stop: bool,
}

impl MusicStream {
    /// Update playback `volume` (`0.0..=1.0`, smoothly glided) and/or `paused`
    /// state (fade-out freeze / fade-in resume).
    pub fn set_control(&self, volume: Option<f32>, paused: Option<bool>) {
        self.control.send_modify(|c| {
            if let Some(v) = volume {
                c.volume = v.clamp(0.0, 1.0);
            }
            if let Some(p) = paused {
                c.paused = p;
            }
        });
    }

    /// Trigger the smooth fade-out while retaining the handle so callers can
    /// escalate to [`Self::stop_immediate_async`] if another track starts first.
    pub fn begin_stop(&self) {
        self.stop.cancel();
    }

    /// Immediately cancel playback without fade-out and wait asynchronously
    /// until the background task closes its audio handles (bounded by
    /// [`IMMEDIATE_STOP_WAIT`]), without blocking the calling thread.
    pub async fn stop_immediate_async(mut self) {
        self.immediate_stop.cancel();
        self.stop.cancel();
        if *self.finished_watch.borrow() {
            return;
        }
        let wait = self.finished_watch.wait_for(|done| *done);
        if tokio::time::timeout(IMMEDIATE_STOP_WAIT, wait)
            .await
            .is_err()
        {
            tracing::debug!("music_pcm: timed out waiting for async immediate stop");
        }
    }

    /// Immediately cancel playback without fade-out so `ffmpeg` and audio
    /// backends close file handles synchronously.
    pub fn stop_immediate(self) {
        self.immediate_stop.cancel();
        self.stop.cancel();
        if self.wait_on_immediate_stop
            && tokio::runtime::Handle::try_current().is_err()
            && let Ok(mut done) = self.finished.0.lock()
        {
            let deadline = Instant::now() + IMMEDIATE_STOP_WAIT;
            while !*done {
                let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                    break;
                };
                let Ok((guard, res)) = self.finished.1.wait_timeout(done, rem) else {
                    break;
                };
                done = guard;
                if res.timed_out() {
                    break;
                }
            }
        }
    }
}

impl Drop for MusicStream {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

struct FinishGuard {
    condvar: Arc<(Mutex<bool>, Condvar)>,
    watch: watch::Sender<bool>,
}

impl Drop for FinishGuard {
    fn drop(&mut self) {
        self.watch.send_modify(|done| *done = true);
        if let Ok(mut done) = self.condvar.0.lock() {
            *done = true;
            self.condvar.1.notify_all();
        }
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

    pub(crate) fn cut_immediate(&mut self) {
        self.on = false;
        self.level = 0.0;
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
    let immediate_stop = CancellationToken::new();
    let finished = Arc::new((Mutex::new(false), Condvar::new()));
    let (finished_tx, finished_watch) = watch::channel(false);
    let task_stop = stop.clone();
    let task_immediate = immediate_stop.clone();
    let task_finished = Arc::clone(&finished);
    let wait_on_immediate_stop = rt.runtime_flavor() == RuntimeFlavor::MultiThread;
    irori_core::task::spawn_on(rt, async move {
        let _finish = FinishGuard {
            condvar: task_finished,
            watch: finished_tx,
        };
        if let Err(e) = run_track(
            track,
            start,
            loop_single,
            ctrl_rx,
            task_stop,
            task_immediate,
            ev_tx.clone(),
        )
        .await
        {
            ev_tx.send(MusicEvent::Failed(format!("{e:#}"))).await.ok();
        }
    });
    MusicStream {
        events: ev_rx,
        control: ctrl_tx,
        stop,
        immediate_stop,
        finished,
        finished_watch,
        wait_on_immediate_stop,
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
    immediate_stop: CancellationToken,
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

    fn cut_immediate(&mut self) {
        self.stopping = true;
        self.envelope.cut_immediate();
    }

    fn poll_pending_signals(&mut self) {
        if self.stopping {
            return;
        }
        if self.stop.is_cancelled() {
            self.begin_stopping();
            return;
        }
        match self.control.has_changed() {
            Ok(true) => self.apply_control(),
            Ok(false) => {}
            Err(_) => self.begin_stopping(),
        }
    }

    async fn wait_while_paused(&mut self) {
        tokio::select! {
            biased;
            () = self.immediate_stop.cancelled() => self.cut_immediate(),
            changed = self.control.changed() => match changed {
                Ok(()) => self.apply_control(),
                Err(_) => self.begin_stopping(),
            },
            () = self.stop.cancelled() => self.begin_stopping(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PumpOutcome {
    Eof { played: usize },
    StoppedEarly,
    Aborted,
}

trait PcmOutput {
    fn write_chunk(
        &mut self,
        samples: Vec<i16>,
    ) -> impl std::future::Future<Output = Result<()>> + Send;
}

impl PcmOutput for out::Output {
    async fn write_chunk(&mut self, samples: Vec<i16>) -> Result<()> {
        self.write(samples).await
    }
}

async fn pump_stream<R, O>(
    reader: &mut R,
    output: &mut O,
    session: &mut Session,
    events: &mpsc::Sender<MusicEvent>,
) -> Result<PumpOutcome>
where
    R: tokio::io::AsyncRead + Unpin,
    O: PcmOutput,
{
    let mut buf = vec![0u8; CHUNK_FRAMES * FRAME_BYTES];
    let mut pending: Vec<u8> = Vec::with_capacity(buf.len() + FRAME_BYTES);
    let mut played = 0usize;
    let mut started_sent = false;

    loop {
        if session.immediate_stop.is_cancelled() {
            session.cut_immediate();
            return Ok(PumpOutcome::Aborted);
        }
        session.poll_pending_signals();
        if session.envelope.silent() {
            if session.stopping {
                return Ok(PumpOutcome::StoppedEarly);
            }
            session.wait_while_paused().await;
            continue;
        }
        let read = tokio::select! {
            biased;
            () = session.immediate_stop.cancelled() => {
                session.cut_immediate();
                return Ok(PumpOutcome::Aborted);
            }
            () = session.stop.cancelled(), if !session.stopping => {
                session.begin_stopping();
                continue;
            }
            changed = session.control.changed(), if !session.stopping => {
                match changed {
                    Ok(()) => session.apply_control(),
                    Err(_) => session.begin_stopping(),
                }
                continue;
            }
            read = reader.read(&mut buf) => read?,
        };
        if read == 0 {
            return Ok(PumpOutcome::Eof { played });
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
            if let Err(err) = events.try_send(MusicEvent::Started) {
                tracing::debug!(?err, "music_pcm: failed to emit Started event");
            }
        }
        played += chunk.len();
        tokio::select! {
            biased;
            () = session.immediate_stop.cancelled() => {
                session.cut_immediate();
                return Ok(PumpOutcome::Aborted);
            }
            res = output.write_chunk(chunk) => res?,
        }
    }
}

async fn run_track(
    track: PathBuf,
    start: Duration,
    loop_single: bool,
    control: watch::Receiver<AudioControl>,
    stop: CancellationToken,
    immediate_stop: CancellationToken,
    events: mpsc::Sender<MusicEvent>,
) -> Result<()> {
    if immediate_stop.is_cancelled() || stop.is_cancelled() {
        return Ok(());
    }
    validate_audio_path(&track)?;
    let meta = tokio::fs::metadata(&track).await?;
    if !meta.is_file() {
        bail!("Music path is not a regular file");
    }
    if immediate_stop.is_cancelled() || stop.is_cancelled() {
        return Ok(());
    }
    let ffmpeg: Arc<Ffmpeg> = tokio::select! {
        biased;
        () = immediate_stop.cancelled() => return Ok(()),
        res = ffmpeg::find() => res.context("Music playback needs ffmpeg, which isn't installed")?,
    };
    if immediate_stop.is_cancelled() || stop.is_cancelled() {
        return Ok(());
    }
    let mut output = tokio::select! {
        biased;
        () = immediate_stop.cancelled() => return Ok(()),
        res = out::Output::open(&ffmpeg) => res?,
    };
    let initial = *control.borrow();
    let mut session = Session {
        envelope: Envelope::new(initial.volume),
        control,
        stop,
        immediate_stop,
        stopping: false,
    };
    session.apply_control();

    let mut decoder =
        process::spawn_piped(&ffmpeg.command(decode_args(&track, start, loop_single)))?;
    let Some(mut stdout) = decoder.stdout.take() else {
        output.abort().await;
        bail!("ffmpeg gave no audio output");
    };
    if let Some(stderr) = decoder.stderr.take() {
        irori_core::task::spawn(log_errors(stderr, "decoding"));
    }

    let outcome = pump_stream(&mut stdout, &mut output, &mut session, &events).await?;
    match outcome {
        PumpOutcome::Aborted => {
            kill_decoder(&mut decoder).await;
            output.abort().await;
        }
        PumpOutcome::StoppedEarly => {
            kill_decoder(&mut decoder).await;
            output.finish().await;
        }
        PumpOutcome::Eof { played } => {
            decoder.wait().await.ok();
            output.finish().await;
            if played == 0 {
                bail!("ffmpeg found no audio in {}", track.display());
            }
            events.send(MusicEvent::Ended).await.ok();
        }
    }
    Ok(())
}

async fn kill_decoder(decoder: &mut tokio::process::Child) {
    decoder.start_kill().ok();
    decoder.wait().await.ok();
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
    const PULSE_BUFFER_MS: &str = "60";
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
        "-fflags",
        "nobuffer",
        "-flags",
        "low_delay",
        "-probesize",
        "32",
        "-analyzeduration",
        "0",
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
    use irori_core_io::process;
    use tokio::io::AsyncWriteExt as _;
    use tokio::process::{Child, ChildStdin};

    use super::{CHANNELS, RATE, log_errors, output_play_args};
    use crate::media::ffmpeg::Ffmpeg;

    const FINISH_TIMEOUT: Duration = Duration::from_secs(3);
    const SILENT_TAIL: Duration = Duration::from_millis(80);
    const STDIN_PIPE_BYTES: i32 = 8 * 1024;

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
            process::tune_stdin_pipe_size(&stdin, STDIN_PIPE_BYTES);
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

        pub(super) async fn abort(self) {
            let Self { mut child, stdin } = self;
            drop(stdin);
            child.start_kill().ok();
            tokio::time::timeout(Duration::from_millis(250), child.wait())
                .await
                .ok();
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

        pub(super) async fn abort(self) {
            drop(self.0);
        }
    }
}

#[cfg(test)]
#[path = "music_pcm_tests.rs"]
mod tests;
