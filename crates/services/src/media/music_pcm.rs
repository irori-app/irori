//! PCM audio-only playback engine (`s16le`, 48 kHz, stereo) with Rust-side
//! quadratic fade envelope (`0.8s` fade-in, `0.6s` fade-out, `0.2s` volume
//! glide), lossless pause/resume without restarting `ffmpeg`, and per-platform
//! low-latency output (`ffmpeg` stdin pipe on Linux/macOS; event-driven WASAPI
//! `super::win_audio::PcmSink` on Windows).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use irori_core::process::{self, CancellationToken};
use irori_core::settings::is_audio_extension;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::runtime::RuntimeFlavor;
use tokio::sync::{mpsc, watch};

use super::ffmpeg::{self, Ffmpeg};

pub const RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;
pub const FRAME_BYTES: usize = CHANNELS as usize * 2;
const CHUNK_FRAMES: usize = RATE as usize / 10;
const FADE_IN: Duration = Duration::from_millis(800);
const FADE_OUT: Duration = Duration::from_millis(600);
const VOLUME_GLIDE: Duration = Duration::from_millis(200);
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

/// Handle to one playing (or paused) audio track. Dropping triggers a 0.6 s
/// fade-out; [`Self::stop_immediate`] aborts with zero fade-out so OS handles
/// release synchronously.
pub struct MusicStream {
    pub events: mpsc::Receiver<MusicEvent>,
    control: watch::Sender<AudioControl>,
    stop: CancellationToken,
    immediate_stop: CancellationToken,
    finished: Arc<(Mutex<bool>, Condvar)>,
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

    /// Immediately cancel playback without the 0.6 s fade-out envelope so
    /// `ffmpeg` and audio backends close file handles synchronously.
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

struct FinishGuard(Arc<(Mutex<bool>, Condvar)>);

impl Drop for FinishGuard {
    fn drop(&mut self) {
        if let Ok(mut done) = self.0.0.lock() {
            *done = true;
            self.0.1.notify_all();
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
    let task_stop = stop.clone();
    let task_immediate = immediate_stop.clone();
    let task_finished = Arc::clone(&finished);
    let wait_on_immediate_stop = rt.runtime_flavor() == RuntimeFlavor::MultiThread;
    irori_core::task::spawn_on(rt, async move {
        let _finish = FinishGuard(task_finished);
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

    let mut buf = vec![0u8; CHUNK_FRAMES * FRAME_BYTES];
    let mut pending: Vec<u8> = Vec::with_capacity(buf.len() + FRAME_BYTES);
    let mut played = 0usize;
    let mut started_sent = false;
    let mut stopped_early = false;
    let mut aborted = false;

    loop {
        if session.immediate_stop.is_cancelled() {
            session.cut_immediate();
            kill_decoder(&mut decoder).await;
            stopped_early = true;
            aborted = true;
            break;
        }
        if session.envelope.silent() {
            if session.stopping {
                kill_decoder(&mut decoder).await;
                stopped_early = true;
                break;
            }
            session.wait_while_paused().await;
            continue;
        }
        let read = tokio::select! {
            biased;
            () = session.immediate_stop.cancelled() => {
                session.cut_immediate();
                kill_decoder(&mut decoder).await;
                stopped_early = true;
                aborted = true;
                break;
            }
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
        tokio::select! {
            biased;
            () = session.immediate_stop.cancelled() => {
                session.cut_immediate();
                kill_decoder(&mut decoder).await;
                stopped_early = true;
                aborted = true;
                break;
            }
            res = output.write(chunk) => res?,
        }
    }

    if aborted {
        output.abort().await;
    } else {
        output.finish().await;
    }
    if !stopped_early {
        if played == 0 {
            bail!("ffmpeg found no audio in {}", track.display());
        }
        events.send(MusicEvent::Ended).await.ok();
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

    #[test]
    fn envelope_cut_immediate_skips_fade_out_completely() {
        let mut envelope = Envelope::new(1.0);
        run_frames(&mut envelope, fade_in_frames() + 10);
        assert!(!envelope.silent());
        envelope.cut_immediate();
        assert!(envelope.silent());
        let out = run_frames(&mut envelope, 1);
        assert_eq!(out, vec![0, 0]);
    }

    #[test]
    fn stop_immediate_cancels_synchronously_without_fade_out_delay() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let stream = play_on(
            rt.handle(),
            PathBuf::from("/nonexistent/song.mp3"),
            Duration::ZERO,
            false,
            0.7,
            false,
        );
        let finished = Arc::clone(&stream.finished);
        let started = Instant::now();
        stream.stop_immediate();
        assert!(
            started.elapsed() < FADE_OUT,
            "stop_immediate must not wait for the 0.6s fade-out envelope"
        );
        assert!(*finished.0.lock().unwrap());
    }
}
