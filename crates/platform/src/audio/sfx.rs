//! Synthesised slot-reel and reveal sound effects for the Library's
//! "Surprise me" shuffle dialog (`UiPrefs::shuffle_sounds`).
//!
//! Short 16-bit 44.1 kHz mono PCM WAVs are generated once and cached under
//! `<cache>/shuffle-sfx/` — zero external audio dependencies are linked.
//! Playback uses the OS native path:
//! - Windows: the shared cue output (`windows/cue_output.rs`), which mixes
//!   overlapping cues.
//! - macOS: `/usr/bin/afplay`.
//! - Linux: `pw-play`, else `paplay`, else `aplay` on `PATH`.

use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use irori_core::Paths;
use irori_core_io::json_store;
#[cfg(not(windows))]
use once_cell::sync::Lazy;
#[cfg(not(windows))]
use parking_lot::Mutex;

/// Sample rate for synthesised cues.
pub const RATE: u32 = 44_100;

/// Minimum spacing between tick sounds on platforms that spawn a CLI player
/// (macOS / Linux) so fast initial reel spins never pile up processes.
#[cfg_attr(windows, allow(dead_code, reason = "used only on non-Windows targets"))]
const CLI_TICK_GAP: Duration = Duration::from_millis(55);

/// Sound cues played by the Surprise Me slot reel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShuffleSfx {
    /// Mechanical reel notch tick. `0..=3` maps spin speed to pitch:
    /// `0` is crispest/brightest during fast spin; `3` is deeper and more
    /// dramatic on the final ticks before landing.
    Tick(u8),
    /// Celebratory lock-in chime played when the winning game is revealed.
    Land,
}

impl ShuffleSfx {
    fn id(self) -> &'static str {
        match self {
            ShuffleSfx::Tick(0) => "tick-0",
            ShuffleSfx::Tick(1) => "tick-1",
            ShuffleSfx::Tick(2) => "tick-2",
            ShuffleSfx::Tick(_) => "tick-3",
            ShuffleSfx::Land => "land",
        }
    }

    /// Map normalised spin progress (`0.0` start .. `1.0` final tick) to one
    /// of the 4 descending pitch buckets.
    pub fn tick_for_progress(progress: f32) -> Self {
        let p = progress.clamp(0.0, 1.0);
        let bucket = if p < 0.35 {
            0
        } else if p < 0.65 {
            1
        } else if p < 0.85 {
            2
        } else {
            3
        };
        ShuffleSfx::Tick(bucket)
    }
}

/// Synthesise 16-bit mono PCM samples at [`RATE`] for `cue`.
pub fn samples(cue: ShuffleSfx) -> Vec<i16> {
    match cue {
        ShuffleSfx::Tick(bucket) => tick_samples(bucket.min(3)),
        ShuffleSfx::Land => land_samples(),
    }
}

fn tick_samples(bucket: u8) -> Vec<i16> {
    // CS2-case-style mechanical wheel peg: sharp wooden/plastic transient +
    // short damped body that steps slightly lower in pitch as the wheel slows.
    let base_freq: f32 = match bucket {
        0 => 1480.0,
        1 => 1320.0,
        2 => 1160.0,
        _ => 980.0,
    };
    let len = (RATE as usize * 22) / 1000; // 22 ms
    let attack = (RATE as usize / 1000).max(1); // 1 ms smooth rise
    let peak = 0.32 * f32::from(i16::MAX);
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / RATE as f32;
        let progress = i as f32 / len as f32;
        let rise = (i as f32 / attack as f32).min(1.0);
        let body_env = (-progress * 6.5).exp() * (1.0 - progress);
        let click_env = (-progress * 26.0).exp();
        let body = (std::f32::consts::TAU * base_freq * t).sin() * 0.72
            + (std::f32::consts::TAU * (base_freq * 2.02) * t).sin() * 0.28;
        let transient = (std::f32::consts::TAU * (base_freq * 3.4) * t).sin() * 0.45;
        let wave = (body * body_env + transient * click_env).clamp(-1.0, 1.0);
        out.push((wave * peak * rise) as i16);
    }
    out
}

fn land_samples() -> Vec<i16> {
    // Warm ascending reveal triad (C5 -> E5 -> G5) with a subtle mechanical
    // lock transient at t=0 and gentle quadratic tail (~260 ms total).
    let notes: &[(f32, usize, usize)] = &[
        (523.25, 0, 110),   // C5
        (659.25, 55, 145),  // E5
        (783.99, 110, 150), // G5
    ];
    let total_ms = 260usize;
    let total_len = (RATE as usize * total_ms) / 1000;
    let attack = (RATE as usize * 3) / 1000;
    let peak = 0.34 * f32::from(i16::MAX);
    let mut mix = vec![0.0_f32; total_len];

    for &(freq, start_ms, dur_ms) in notes {
        let start = (RATE as usize * start_ms) / 1000;
        let dur = (RATE as usize * dur_ms) / 1000;
        for i in 0..dur {
            let idx = start + i;
            if idx >= total_len {
                break;
            }
            let t = i as f32 / RATE as f32;
            let p = i as f32 / dur as f32;
            let rise = (i as f32 / attack.max(1) as f32).min(1.0);
            let fall = (1.0 - p).powi(2);
            let tone = (std::f32::consts::TAU * freq * t).sin() * 0.78
                + (std::f32::consts::TAU * (freq * 2.0) * t).sin() * 0.22;
            mix[idx] += tone * rise * fall * 0.55;
        }
    }

    mix.into_iter()
        .map(|v| (v.clamp(-1.0, 1.0) * peak) as i16)
        .collect()
}

/// Encode mono 16-bit [`RATE`] PCM samples into a standard WAV container.
pub fn wav(samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

fn cache_file(cue: ShuffleSfx) -> PathBuf {
    Paths::get()
        .cache
        .join("shuffle-sfx")
        .join(format!("{}.wav", cue.id()))
}

fn ensure_wav(path: &Path, cue: ShuffleSfx) -> anyhow::Result<()> {
    if path.is_file() {
        return Ok(());
    }
    json_store::write_bytes(path, &wav(&samples(cue)))
}

#[cfg(not(windows))]
#[derive(Default)]
struct CliThrottle {
    last: Mutex<Option<Instant>>,
    sounding: AtomicBool,
}

#[cfg(not(windows))]
static CLI_THROTTLE: Lazy<CliThrottle> = Lazy::new(CliThrottle::default);

/// Whether a cue should play on CLI-backed platforms (macOS/Linux) given the
/// previous tick timestamp and whether a player process is still running.
#[cfg_attr(windows, allow(dead_code, reason = "used only on non-Windows targets"))]
pub fn should_play_cli(
    cue: ShuffleSfx,
    now: Instant,
    last: Option<Instant>,
    sounding: bool,
) -> bool {
    if matches!(cue, ShuffleSfx::Land) {
        return true;
    }
    !sounding && last.is_none_or(|at| now.saturating_duration_since(at) >= CLI_TICK_GAP)
}

#[cfg(not(windows))]
fn cli_player() -> Option<&'static Path> {
    static FOUND: once_cell::sync::OnceCell<Option<PathBuf>> = once_cell::sync::OnceCell::new();
    FOUND
        .get_or_init(|| {
            if cfg!(target_os = "macos") {
                return Some(PathBuf::from("/usr/bin/afplay")).filter(|p| p.is_file());
            }
            ["pw-play", "paplay", "aplay"]
                .into_iter()
                .find_map(|name| which::which(name).ok())
        })
        .as_deref()
}

#[cfg(not(windows))]
async fn play_file(path: &Path) {
    use irori_core::cmd_spec::CommandSpec;
    use irori_core_io::process::{self, RunOptions};
    let Some(program) = cli_player() else {
        return;
    };
    let quiet = program
        .file_name()
        .is_some_and(|name| name == "aplay")
        .then_some("-q");
    let spec = CommandSpec::new(program).args(quiet).arg(path);
    if let Err(e) = process::run(&spec, RunOptions::default()).await {
        tracing::debug!("shuffle sfx: {e:#}");
    }
}

/// Capture the current shuffle session before scheduling any file work.
/// Both cache preparation and decode run on the same blocking worker.
#[cfg(windows)]
pub fn play_cue_async(cue: ShuffleSfx) -> impl Future<Output = ()> {
    let request = super::begin_cue(super::CueGroup::Shuffle);
    async move {
        let result = irori_core::task::spawn_blocking(move || {
            let path = cache_file(cue);
            ensure_wav(&path, cue)?;
            request.play_file(&path);
            Ok::<_, anyhow::Error>(())
        })
        .await;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::debug!("shuffle sfx: {e:#}"),
            Err(e) => tracing::debug!("shuffle sfx: {e}"),
        }
    }
}

/// Wake the sound output before the reel spins, so its first ticks are heard.
/// Does nothing when the reel is muted.
#[cfg_attr(
    not(windows),
    expect(unused_variables, reason = "the system player opens the output itself")
)]
pub fn warm_shuffle_sfx(muted: bool) {
    #[cfg(windows)]
    if !muted {
        super::warm_cues();
    }
}

/// Immediately stop any currently playing asynchronous shuffle sound effect.
pub fn stop_shuffle_sfx() {
    #[cfg(windows)]
    super::stop_cues(super::CueGroup::Shuffle);
}

/// Try to reserve a playback slot for `cue` on CLI-throttled platforms.
/// Returns `true` when playback should proceed.
#[cfg(not(windows))]
pub fn begin_playback_slot(cue: ShuffleSfx) -> bool {
    let now = Instant::now();
    let mut last = CLI_THROTTLE.last.lock();
    if !should_play_cli(
        cue,
        now,
        *last,
        CLI_THROTTLE.sounding.load(Ordering::Relaxed),
    ) {
        return false;
    }
    *last = Some(now);
    CLI_THROTTLE.sounding.store(true, Ordering::Relaxed);
    true
}

/// Try to reserve a playback slot for `cue` on CLI-throttled platforms.
/// Windows mixes cues without blocking, so playback always proceeds.
#[cfg(windows)]
pub fn begin_playback_slot(_cue: ShuffleSfx) -> bool {
    true
}

/// Release the playback slot after [`play_cue_async`] finishes.
pub fn end_playback_slot() {
    #[cfg(not(windows))]
    CLI_THROTTLE.sounding.store(false, Ordering::Relaxed);
}

/// Synthesise (if not cached) and play `cue` asynchronously on `tokio`.
#[cfg(not(windows))]
pub async fn play_cue_async(cue: ShuffleSfx) {
    let path = cache_file(cue);
    let written = {
        let path = path.clone();
        irori_core::task::spawn_blocking(move || ensure_wav(&path, cue)).await
    };
    match written {
        Ok(Ok(())) => play_file(&path).await,
        Ok(Err(e)) => tracing::debug!("shuffle sfx: {e:#}"),
        Err(e) => tracing::debug!("shuffle sfx: {e}"),
    }
    end_playback_slot();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_are_short_non_clipping_and_fade_smoothly() {
        for cue in [
            ShuffleSfx::Tick(0),
            ShuffleSfx::Tick(1),
            ShuffleSfx::Tick(2),
            ShuffleSfx::Tick(3),
            ShuffleSfx::Land,
        ] {
            let s = samples(cue);
            assert!(!s.is_empty(), "{cue:?} must not be empty");
            let max_len = match cue {
                ShuffleSfx::Tick(_) => RATE as usize / 20, // <= 50 ms
                ShuffleSfx::Land => RATE as usize / 3,     // <= 333 ms
            };
            assert!(s.len() <= max_len, "{cue:?} length {}", s.len());
            let peak = s.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
            assert!(peak > 500, "{cue:?} should be audible (peak={peak})");
            assert!(
                peak < i16::MAX as u16 / 2,
                "{cue:?} peak {peak} should stay comfortably below clipping"
            );
            assert!(
                s[0].unsigned_abs() < 300 && s[s.len() - 1].unsigned_abs() < 300,
                "{cue:?} edges should stay near zero to avoid pops"
            );
        }
    }

    #[test]
    fn wav_header_matches_pcm_mono_44100() {
        let data = wav(&[0, 1200, -1200, 400]);
        assert_eq!(&data[0..4], b"RIFF");
        assert_eq!(&data[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(data[4..8].try_into().unwrap()), 36 + 8);
        assert_eq!(u32::from_le_bytes(data[24..28].try_into().unwrap()), RATE);
        assert_eq!(&data[36..40], b"data");
        assert_eq!(data.len(), 44 + 8);
    }

    #[test]
    fn tick_progress_maps_into_four_buckets() {
        assert_eq!(ShuffleSfx::tick_for_progress(0.0), ShuffleSfx::Tick(0));
        assert_eq!(ShuffleSfx::tick_for_progress(0.5), ShuffleSfx::Tick(1));
        assert_eq!(ShuffleSfx::tick_for_progress(0.75), ShuffleSfx::Tick(2));
        assert_eq!(ShuffleSfx::tick_for_progress(0.95), ShuffleSfx::Tick(3));
    }

    #[test]
    fn cli_throttle_drops_overlapping_ticks_but_always_plays_land() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        assert!(should_play_cli(ShuffleSfx::Tick(0), t0, None, false));
        assert!(!should_play_cli(
            ShuffleSfx::Tick(0),
            ms(20),
            Some(t0),
            false
        ));
        assert!(!should_play_cli(
            ShuffleSfx::Tick(0),
            ms(100),
            Some(t0),
            true
        ));
        assert!(should_play_cli(
            ShuffleSfx::Tick(0),
            ms(100),
            Some(t0),
            false
        ));
        assert!(should_play_cli(ShuffleSfx::Land, ms(5), Some(t0), true));
    }
}
