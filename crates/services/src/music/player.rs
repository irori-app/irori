//! Playing one song: ffmpeg decodes it to raw 16-bit stereo samples at
//! [`RATE`], [`Envelope`] scales them for the volume and the fades, and
//! [`Output`] hands them to the system. The decoder only runs as fast as
//! the output takes the samples, so nothing reads ahead.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use irori_core::process::{self, CancellationToken};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};

use super::output::Output;
use crate::media::ffmpeg::Ffmpeg;

/// Samples per second, per channel.
pub(super) const RATE: u32 = 48_000;
/// Stereo.
pub(super) const CHANNELS: u16 = 2;
/// Bytes in one frame: a 16-bit sample per channel.
pub(super) const FRAME_BYTES: usize = CHANNELS as usize * 2;
/// Frames read and handed over at a time: a tenth of a second.
const CHUNK_FRAMES: usize = RATE as usize / 10;
/// How long a song takes to come in, and to go away.
const FADE_IN: Duration = Duration::from_millis(800);
const FADE_OUT: Duration = Duration::from_millis(600);

/// ffmpeg's arguments to decode `song` to raw samples on its stdout. Only
/// local files may be read (`file:`), whatever the name looks like.
pub(super) fn decode_args(song: &Path) -> Vec<OsString> {
    let mut input = OsString::from("file:");
    input.push(song);
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-nostdin",
        "-loglevel",
        "error",
        "-protocol_whitelist",
        "file",
        "-i",
    ]
    .map(OsString::from)
    .to_vec();
    args.push(input);
    let rate = RATE.to_string();
    let channels = CHANNELS.to_string();
    args.extend(
        [
            "-map", "0:a:0", "-vn", "-ac", &channels, "-ar", &rate, "-f", "s16le", "pipe:1",
        ]
        .map(OsString::from),
    );
    args
}

/// The volume a song plays at, with its fade in and, once asked for, its
/// fade out. Fades follow the square of their progress, which the ear
/// hears as an even change.
#[derive(Debug)]
pub(super) struct Envelope {
    volume: f32,
    /// How far into the fade it is: 0 is silent, 1 is the full volume.
    level: f32,
    rise: f32,
    fall: Option<f32>,
}

impl Envelope {
    pub(super) fn new(volume: f32) -> Self {
        Self {
            volume: volume.clamp(0.0, 1.0),
            level: 0.0,
            rise: 1.0 / frames(FADE_IN),
            fall: None,
        }
    }

    pub(super) fn fade_out(&mut self) {
        self.fall.get_or_insert(1.0 / frames(FADE_OUT));
    }

    pub(super) fn fading_out(&self) -> bool {
        self.fall.is_some()
    }

    /// Faded out completely: nothing more needs to play.
    pub(super) fn ended(&self) -> bool {
        self.fall.is_some() && self.level <= 0.0
    }

    /// Scale interleaved stereo `samples`, moving the fades along.
    pub(super) fn apply(&mut self, samples: &mut [i16]) {
        for frame in samples.chunks_mut(usize::from(CHANNELS)) {
            self.level = match self.fall {
                Some(step) => (self.level - step).max(0.0),
                None => (self.level + self.rise).min(1.0),
            };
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
    // `gain` is at most 1, so the result stays within i16.
    (f32::from(sample) * gain).round() as i16
}

/// Little-endian 16-bit samples from `bytes`; a trailing odd byte is left
/// out.
pub(super) fn samples(bytes: &[u8]) -> Vec<i16> {
    let (pairs, _) = bytes.as_chunks::<2>();
    pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect()
}

/// How one pass through the song ended.
enum Pass {
    /// The song played to its end, giving this many samples.
    Played(usize),
    /// The music was stopped and has faded out.
    FadedOut,
}

/// Play `song` at `volume` until `stop`, then fade out. The song starts
/// again whenever it ends.
pub(super) async fn run(
    ffmpeg: Arc<Ffmpeg>,
    song: PathBuf,
    volume: f32,
    stop: CancellationToken,
) -> Result<()> {
    let mut output = Output::open(&ffmpeg).await?;
    let mut envelope = Envelope::new(volume);
    loop {
        match play_once(&ffmpeg, &song, &mut envelope, &mut output, &stop).await? {
            Pass::FadedOut => break,
            // A file ffmpeg can't decode would otherwise be retried forever.
            Pass::Played(0) => bail!("ffmpeg found no sound in {}", song.display()),
            Pass::Played(_) => {}
        }
    }
    output.finish().await;
    Ok(())
}

async fn play_once(
    ffmpeg: &Ffmpeg,
    song: &Path,
    envelope: &mut Envelope,
    output: &mut Output,
    stop: &CancellationToken,
) -> Result<Pass> {
    let mut decoder = process::spawn_piped(&ffmpeg.command(decode_args(song)))?;
    let Some(mut stdout) = decoder.stdout.take() else {
        bail!("ffmpeg gave no output");
    };
    if let Some(stderr) = decoder.stderr.take() {
        irori_core::task::spawn(log_errors(stderr, "decoding"));
    }
    let mut buf = vec![0u8; CHUNK_FRAMES * FRAME_BYTES];
    let mut pending: Vec<u8> = Vec::with_capacity(buf.len() + FRAME_BYTES);
    let mut played = 0;
    loop {
        let read = tokio::select! {
            read = stdout.read(&mut buf) => read?,
            () = stop.cancelled(), if !envelope.fading_out() => {
                envelope.fade_out();
                continue;
            }
        };
        if read == 0 {
            if let Err(e) = decoder.wait().await {
                tracing::debug!("game music: waiting for ffmpeg: {e}");
            }
            return Ok(Pass::Played(played));
        }
        pending.extend_from_slice(buf.get(..read).unwrap_or_default());
        // Only whole frames: a read can end in the middle of one.
        let whole = pending.len() - pending.len() % FRAME_BYTES;
        let mut chunk = samples(pending.get(..whole).unwrap_or_default());
        pending.drain(..whole);
        envelope.apply(&mut chunk);
        played += chunk.len();
        output.write(chunk).await?;
        if envelope.ended() {
            if let Err(e) = decoder.start_kill() {
                tracing::debug!("game music: stopping ffmpeg: {e}");
            }
            return Ok(Pass::FadedOut);
        }
    }
}

/// Log the last thing ffmpeg complained about, if anything.
pub(super) async fn log_errors(stderr: impl tokio::io::AsyncRead + Unpin, what: &str) {
    let mut last = String::new();
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if !line.trim().is_empty() {
            last = line;
        }
    }
    if !last.is_empty() {
        tracing::warn!("game music: ffmpeg {what}: {last}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: i16 = 10_000;

    fn run_frames(envelope: &mut Envelope, frames: usize) -> Vec<i16> {
        let mut samples = vec![LOUD; frames * usize::from(CHANNELS)];
        envelope.apply(&mut samples);
        samples
    }

    #[test]
    fn songs_fade_in_to_the_volume_chosen() {
        let mut envelope = Envelope::new(0.5);
        let start = run_frames(&mut envelope, 1);
        assert!(start[0] < 10, "starts near silence: {}", start[0]);
        let rest = run_frames(&mut envelope, frames(FADE_IN) as usize);
        assert_eq!(rest.last(), Some(&(LOUD / 2)), "half volume once faded in");
        // Never louder than asked, and the channels stay together.
        assert!(rest.iter().all(|s| *s <= LOUD / 2));
        assert!(rest.chunks(2).all(|f| f[0] == f[1]));
    }

    #[test]
    fn a_fade_out_reaches_silence_and_ends() {
        let mut envelope = Envelope::new(1.0);
        run_frames(&mut envelope, frames(FADE_IN) as usize + 10);
        envelope.fade_out();
        assert!(envelope.fading_out() && !envelope.ended());
        let out = run_frames(&mut envelope, frames(FADE_OUT) as usize + 1);
        assert_eq!(out.last(), Some(&0));
        assert!(envelope.ended());
        // Asking again doesn't restart it.
        envelope.fade_out();
        assert!(envelope.ended());
    }

    #[test]
    fn stopping_during_the_fade_in_goes_down_from_where_it_was() {
        let mut envelope = Envelope::new(1.0);
        let up = run_frames(&mut envelope, 100);
        envelope.fade_out();
        let down = run_frames(&mut envelope, 1);
        assert!(down[0] <= up[up.len() - 1]);
    }

    #[test]
    fn samples_are_read_little_endian_whole_only() {
        assert_eq!(samples(&[0x34, 0x12, 0xff, 0xff, 0x01]), [0x1234, -1]);
    }

    #[test]
    fn ffmpeg_reads_only_the_local_file_and_writes_raw_stereo() {
        let args: Vec<String> = decode_args(Path::new("/music/-a song.mp3"))
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let input = args.iter().position(|a| a == "-i").unwrap();
        assert_eq!(args[input + 1], "file:/music/-a song.mp3");
        assert_eq!(args[input - 1], "file");
        assert_eq!(
            &args[args.len() - 7..],
            ["-ac", "2", "-ar", "48000", "-f", "s16le", "pipe:1"]
        );
    }
}
