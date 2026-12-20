//! Playing a game's songs: ffmpeg decodes one to raw 16-bit stereo samples
//! at [`RATE`], [`Envelope`] scales them for the volume and the fades, and
//! [`Output`] hands them to the system. The decoder only runs as fast as
//! the output takes the samples, so nothing reads ahead, and while paused
//! it waits, reading nothing. When a song ends another follows
//! ([`Playlist`]).

use std::ffi::OsString;
use std::hash::{BuildHasher as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use irori_core::process::{self, CancellationToken};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::sync::watch;

use super::Control;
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
/// How long the music takes to come in (or back), and to go away.
const FADE_IN: Duration = Duration::from_millis(800);
const FADE_OUT: Duration = Duration::from_millis(600);
/// How long a change of volume takes, so it doesn't jump.
const VOLUME_GLIDE: Duration = Duration::from_millis(200);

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

/// The volume the music plays at, its fades in and out, and changes of
/// volume while it plays. Fades follow the square of their progress, which
/// the ear hears as an even change.
#[derive(Debug)]
pub(super) struct Envelope {
    volume: f32,
    /// The volume [`Self::volume`] glides to.
    target: f32,
    /// How far in the music is: 0 is silent, 1 is the full volume.
    level: f32,
    /// Whether the music should be heard: it fades in while so, out while
    /// not.
    on: bool,
}

impl Envelope {
    pub(super) fn new(volume: f32) -> Self {
        let volume = volume.clamp(0.0, 1.0);
        Self {
            volume,
            target: volume,
            level: 0.0,
            on: true,
        }
    }

    /// Fade in (`true`) or out (`false`) from wherever the fade is.
    pub(super) fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    pub(super) fn set_volume(&mut self, volume: f32) {
        self.target = volume.clamp(0.0, 1.0);
    }

    /// Faded out completely: nothing needs to be heard until it is on
    /// again.
    pub(super) fn silent(&self) -> bool {
        !self.on && self.level <= 0.0
    }

    /// Scale interleaved stereo `samples`, moving the fades and the volume
    /// along.
    pub(super) fn apply(&mut self, samples: &mut [i16]) {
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
    // `gain` is at most 1, so the result stays within i16.
    (f32::from(sample) * gain).round() as i16
}

/// Little-endian 16-bit samples from `bytes`; a trailing odd byte is left
/// out.
pub(super) fn samples(bytes: &[u8]) -> Vec<i16> {
    let (pairs, _) = bytes.as_chunks::<2>();
    pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect()
}

/// The order songs play in: the first one, then the others at random,
/// never the same one twice in a row. One song repeats.
pub(super) struct Playlist {
    songs: Vec<PathBuf>,
    last: Option<usize>,
}

impl Playlist {
    pub(super) fn new(songs: Vec<PathBuf>) -> Self {
        Self { songs, last: None }
    }

    pub(super) fn len(&self) -> usize {
        self.songs.len()
    }

    pub(super) fn next(&mut self) -> Option<&Path> {
        let index = next_index(self.songs.len(), self.last, roll())?;
        self.last = Some(index);
        self.songs.get(index).map(PathBuf::as_path)
    }
}

/// Which of `len` songs plays after `last`, `random` choosing among the
/// others.
fn next_index(len: usize, last: Option<usize>, random: u64) -> Option<usize> {
    match (len, last) {
        (0, _) => None,
        (_, None) | (1, _) => Some(0),
        (_, Some(last)) => {
            // Any song but the last: pick among the other `len - 1`, then
            // step over the last one.
            let others = len as u64 - 1;
            let pick = usize::try_from(random % others).ok()?;
            Some(if pick >= last { pick + 1 } else { pick })
        }
    }
}

/// A random number, different on every call (as "Surprise me" draws).
fn roll() -> u64 {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    hasher.finish()
}

/// What a playing game's music is told and how far it got: shared by the
/// songs it plays one after another.
struct Session {
    envelope: Envelope,
    control: watch::Receiver<Control>,
    stop: CancellationToken,
    /// Stopped: fading out for good.
    stopping: bool,
}

impl Session {
    /// Follow the latest volume and pause.
    fn apply_control(&mut self) {
        let control = *self.control.borrow_and_update();
        self.envelope.set_volume(control.volume);
        if !self.stopping {
            self.envelope.set_on(!control.paused);
        }
    }

    fn begin_stopping(&mut self) {
        self.stopping = true;
        self.envelope.set_on(false);
    }

    /// Wait, playing nothing, for the music to be resumed or stopped.
    async fn wait_while_paused(&mut self) {
        tokio::select! {
            changed = self.control.changed() => match changed {
                Ok(()) => self.apply_control(),
                // The music was let go of: same as stopped.
                Err(_) => self.begin_stopping(),
            },
            () = self.stop.cancelled() => self.begin_stopping(),
        }
    }
}

/// How one pass through a song ended.
enum Pass {
    /// The song played to its end, giving this many samples.
    Played(usize),
    /// The music was stopped and has faded out.
    Stopped,
}

/// Play `songs` ([`Playlist`]) as `control` says until `stop`, then fade
/// out.
pub(super) async fn run(
    ffmpeg: Arc<Ffmpeg>,
    songs: Vec<PathBuf>,
    control: watch::Receiver<Control>,
    now: watch::Sender<Option<String>>,
    stop: CancellationToken,
) -> Result<()> {
    let mut output = Output::open(&ffmpeg).await?;
    let volume = control.borrow().volume;
    let mut session = Session {
        envelope: Envelope::new(volume),
        control,
        stop,
        stopping: false,
    };
    session.apply_control();
    let mut playlist = Playlist::new(songs);
    let mut silent_in_a_row = 0;
    while let Some(song) = playlist.next().map(Path::to_path_buf) {
        let name = song.file_name().map(|n| n.to_string_lossy().into_owned());
        now.send_replace(name);
        match play_once(&ffmpeg, &song, &mut session, &mut output).await? {
            Pass::Stopped => break,
            Pass::Played(0) => {
                tracing::warn!("game music: ffmpeg found no sound in {}", song.display());
                silent_in_a_row += 1;
                // Files ffmpeg can't decode would otherwise be retried forever.
                if silent_in_a_row >= playlist.len() {
                    bail!("none of the game's songs could be played");
                }
            }
            Pass::Played(_) => silent_in_a_row = 0,
        }
    }
    output.finish().await;
    Ok(())
}

async fn play_once(
    ffmpeg: &Ffmpeg,
    song: &Path,
    session: &mut Session,
    output: &mut Output,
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
        if session.envelope.silent() {
            if session.stopping {
                if let Err(e) = decoder.start_kill() {
                    tracing::debug!("game music: stopping ffmpeg: {e}");
                }
                return Ok(Pass::Stopped);
            }
            // Paused: the decoder waits where it is, so the song goes on
            // from there.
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
        session.envelope.apply(&mut chunk);
        played += chunk.len();
        output.write(chunk).await?;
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

    fn fade_in_frames() -> usize {
        frames(FADE_IN) as usize
    }

    #[test]
    fn songs_fade_in_to_the_volume_chosen() {
        let mut envelope = Envelope::new(0.5);
        let start = run_frames(&mut envelope, 1);
        assert!(start[0] < 10, "starts near silence: {}", start[0]);
        let rest = run_frames(&mut envelope, fade_in_frames());
        assert_eq!(rest.last(), Some(&(LOUD / 2)), "half volume once faded in");
        // Never louder than asked, and the channels stay together.
        assert!(rest.iter().all(|s| *s <= LOUD / 2));
        assert!(rest.chunks(2).all(|f| f[0] == f[1]));
    }

    #[test]
    fn a_pause_fades_to_silence_and_resuming_fades_back() {
        let mut envelope = Envelope::new(1.0);
        run_frames(&mut envelope, fade_in_frames() + 10);
        envelope.set_on(false);
        assert!(!envelope.silent(), "still fading out");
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
        let steps = gliding.chunks(2).map(|f| f[0]).collect::<Vec<_>>();
        assert!(steps.windows(2).all(|w| w[0] - w[1] <= 2), "no jumps");
        assert_eq!(steps.last(), Some(&(LOUD / 5)));
    }

    #[test]
    fn the_first_song_leads_then_others_never_repeat_back_to_back() {
        assert_eq!(next_index(0, None, 7), None);
        assert_eq!(next_index(3, None, 7), Some(0), "the first one first");
        assert_eq!(next_index(1, Some(0), 7), Some(0), "one song repeats");
        for random in 0..20 {
            for last in 0..4 {
                let next = next_index(4, Some(last), random).unwrap();
                assert!(next < 4 && next != last, "{last} then {next}");
            }
        }
        // Every other song can come up.
        let after_one: std::collections::BTreeSet<_> =
            (0..6).filter_map(|r| next_index(4, Some(1), r)).collect();
        assert_eq!(after_one, [0, 2, 3].into());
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
