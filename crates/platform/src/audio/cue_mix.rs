//! Headless half of the Windows cue output (`windows/cue_output.rs`): decodes
//! short WAV cues, mixes the ones that overlap and decides how long the
//! output stays open.
//!
//! An output that opens anew for every cue lets the audio hardware fall
//! asleep in between, and waking it swallows cues of 20 to 400 ms. One output
//! therefore stays open for [`LINGER`] after the last activity, then closes so
//! that an unattended Irori uses no CPU and never keeps the PC awake.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};

/// Frames per second of the mix.
pub(crate) const MIX_RATE: u32 = 48_000;
/// Interleaved channels of the mix.
pub(crate) const MIX_CHANNELS: usize = 2;
/// How long the output stays open without any activity.
pub(crate) const LINGER: Duration = Duration::from_secs(60);
/// Cues that sound at once; the oldest gives way to a new one.
const MAX_VOICES: usize = 12;
/// Length of the ramp that ends a stopped cue without a click (4 ms).
const FADE_FRAMES: usize = MIX_RATE as usize / 250;
/// Longest cue decoded; anything longer is left to the system player.
const MAX_SECONDS: usize = 30;

/// Which sounds belong together, so stopping one kind leaves the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CueGroup {
    /// Big Picture's navigation cues.
    Navigation,
    /// Big Picture's startup jingle.
    Intro,
    /// The "Surprise me" slot reel.
    Shuffle,
}

/// What callers ask of the output.
#[derive(Debug, Clone)]
pub(crate) enum Command<T> {
    /// Open the output, or keep it open, because cues may follow.
    Warm,
    Play(CueGroup, T),
    Stop(CueGroup),
}

#[derive(Clone)]
struct Voice {
    group: CueGroup,
    samples: Arc<[f32]>,
    /// Next interleaved sample.
    pos: usize,
    /// Frames left of the ending ramp, once stopped.
    fade: Option<usize>,
}

/// The cues sounding now and since when nothing has happened.
pub(crate) struct CueMixer {
    voices: VecDeque<Voice>,
    last_activity: Instant,
}

impl CueMixer {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            voices: VecDeque::new(),
            last_activity: now,
        }
    }

    pub(crate) fn apply(&mut self, command: Command<Arc<[f32]>>, now: Instant) {
        match command {
            Command::Warm => self.last_activity = now,
            Command::Play(group, samples) => {
                self.last_activity = now;
                if self.voices.len() >= MAX_VOICES {
                    self.voices.pop_front();
                }
                self.voices.push_back(Voice {
                    group,
                    samples,
                    pos: 0,
                    fade: None,
                });
            }
            Command::Stop(group) => {
                for voice in self.voices.iter_mut().filter(|v| v.group == group) {
                    voice.fade.get_or_insert(FADE_FRAMES);
                }
            }
        }
    }

    /// Fill `out` (interleaved stereo) with the mix. Returns whether anything
    /// sounded; `out` is silence otherwise.
    pub(crate) fn render(&mut self, out: &mut [f32], now: Instant) -> bool {
        out.fill(0.0);
        if self.voices.is_empty() {
            return false;
        }
        self.last_activity = now;
        for voice in &mut self.voices {
            let rest = voice.samples.get(voice.pos..).unwrap_or(&[]);
            let mut written = 0;
            for (dst, src) in out
                .chunks_exact_mut(MIX_CHANNELS)
                .zip(rest.chunks_exact(MIX_CHANNELS))
            {
                let gain = match &mut voice.fade {
                    None => 1.0,
                    Some(0) => break,
                    Some(left) => {
                        *left -= 1;
                        *left as f32 / FADE_FRAMES as f32
                    }
                };
                for (d, s) in dst.iter_mut().zip(src) {
                    *d += s * gain;
                }
                written += MIX_CHANNELS;
            }
            voice.pos += written;
        }
        self.voices
            .retain(|v| v.pos < v.samples.len() && v.fade != Some(0));
        for sample in out {
            *sample = sample.clamp(-1.0, 1.0);
        }
        true
    }

    /// Whether the output has no reason left to stay open.
    pub(crate) fn finished(&self, now: Instant) -> bool {
        self.voices.is_empty() && now.saturating_duration_since(self.last_activity) >= LINGER
    }
}

/// Prepare a packet without consuming any voices until the device accepts
/// it. Both deques reuse their capacity. Only the cursors and Arc handles are
/// copied, never the PCM data.
pub(super) struct PacketMixer {
    active: CueMixer,
    staged: CueMixer,
}

impl PacketMixer {
    pub fn new(now: Instant) -> Self {
        Self {
            active: CueMixer::new(now),
            staged: CueMixer::new(now),
        }
    }

    pub fn finished(&self, now: Instant) -> bool {
        self.active.finished(now)
    }

    pub fn write(
        &mut self,
        commands: &[Command<super::cue_queue::Sound>],
        out: &mut [f32],
        now: Instant,
        release: impl FnOnce(bool) -> Result<()>,
    ) -> Result<()> {
        if commands.is_empty() && self.active.voices.is_empty() {
            return release(false);
        }
        self.staged.last_activity = self.active.last_activity;
        self.staged
            .voices
            .extend(self.active.voices.iter().cloned());
        for command in commands {
            let next = match command {
                Command::Play(group, sound) => Command::Play(*group, sound.samples.clone()),
                Command::Warm => Command::Warm,
                Command::Stop(group) => Command::Stop(*group),
            };
            self.staged.apply(next, now);
        }
        let result = release(self.staged.render(out, now));
        if result.is_ok() {
            std::mem::swap(&mut self.active, &mut self.staged);
        }
        self.staged.voices.clear();
        result
    }
}

/// Decode a PCM WAV (8, 16 or 24 bits, mono or stereo) into interleaved
/// stereo at [`MIX_RATE`].
pub(crate) fn decode_wav(bytes: &[u8]) -> Result<Arc<[f32]>> {
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        bail!("not a RIFF WAVE file");
    }
    let mut fmt = None;
    let mut rest = bytes.get(12..).unwrap_or(&[]);
    while let Some((header, body)) = rest.split_at_checked(8) {
        let len = u32_at(header, 4)? as usize;
        let payload = body.get(..len.min(body.len())).unwrap_or(&[]);
        if header.starts_with(b"fmt ") {
            fmt = Some(payload);
        } else if header.starts_with(b"data") {
            return decode_pcm(fmt.context("sound data before its format")?, payload);
        }
        rest = body.get(len.saturating_add(len % 2)..).unwrap_or(&[]);
    }
    bail!("no sound data")
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16> {
    let raw = bytes.get(at..at + 2).context("truncated WAV")?;
    Ok(u16::from_le_bytes(raw.try_into()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32> {
    let raw = bytes.get(at..at + 4).context("truncated WAV")?;
    Ok(u32::from_le_bytes(raw.try_into()?))
}

fn decode_pcm(fmt: &[u8], data: &[u8]) -> Result<Arc<[f32]>> {
    let (format, channels) = (u16_at(fmt, 0)?, u16_at(fmt, 2)?);
    let (rate, bits) = (u32_at(fmt, 4)?, u16_at(fmt, 14)?);
    if format != 1 || !matches!(channels, 1 | 2) || !(8_000..=192_000).contains(&rate) {
        bail!("unsupported WAV (format {format}, {channels} channels, {rate} Hz)");
    }
    let samples: Vec<f32> = match bits {
        8 => data
            .iter()
            .map(|b| (f32::from(*b) - 128.0) / 128.0)
            .collect(),
        16 => data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0)
            .collect(),
        24 => data
            .as_chunks::<3>()
            .0
            .iter()
            .map(|[a, b, c]| (i32::from_le_bytes([0, *a, *b, *c]) >> 8) as f32 / 8_388_608.0)
            .collect(),
        _ => bail!("unsupported WAV ({bits} bits)"),
    };
    let frames: Vec<[f32; 2]> = if channels == 1 {
        samples.iter().map(|s| [*s, *s]).collect()
    } else {
        samples.as_chunks::<2>().0.to_vec()
    };
    if frames.is_empty() || frames.len() > rate as usize * MAX_SECONDS {
        bail!("a cue of {} frames at {rate} Hz", frames.len());
    }
    Ok(resample(&frames, rate))
}

/// Resample to [`MIX_RATE`] with a Catmull-Rom curve.
fn resample(frames: &[[f32; 2]], rate: u32) -> Arc<[f32]> {
    if rate == MIX_RATE {
        return frames.as_flattened().into();
    }
    let at = |ix: usize| frames.get(ix).copied().unwrap_or_default();
    let len = frames.len() as u64 * u64::from(MIX_RATE) / u64::from(rate);
    let mut out = Vec::with_capacity(len as usize * MIX_CHANNELS);
    for i in 0..len {
        let scaled = i * u64::from(rate);
        let ix = (scaled / u64::from(MIX_RATE)) as usize;
        let t = (scaled % u64::from(MIX_RATE)) as f32 / MIX_RATE as f32;
        let before = if ix == 0 { [0.0; 2] } else { at(ix - 1) };
        let (from, to, after) = (at(ix), at(ix + 1), at(ix + 2));
        for (((a, b), c), d) in before.into_iter().zip(from).zip(to).zip(after) {
            out.push(
                b + 0.5
                    * t
                    * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a))),
            );
        }
    }
    out.into()
}

#[cfg(test)]
#[path = "cue_mix_tests.rs"]
mod tests;
