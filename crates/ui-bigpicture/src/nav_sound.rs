//! Big Picture's navigation sounds (`iroriBigPicture.sounds`): a short tone
//! when the focus moves, something opens, something closes or the tab
//! changes.
//!
//! The tones are made here (a few milliseconds of samples, see [`samples`])
//! and written once per style, cue and volume as WAV files in the cache.
//! Irori links no audio library: the system plays them. On Windows they go
//! through one output that stays open while Big Picture is in use and mixes
//! them (`irori_platform::audio`, no process); macOS plays with `afplay`;
//! Linux with PipeWire's `pw-play`, else PulseAudio's `paplay`, else ALSA's
//! `aplay`, whichever is on `PATH`. Without one there is no sound and the
//! setting's help says what is needed.
//!
//! A held direction repeats many times a second, so a move plays only when
//! the previous tone has finished and a little time has passed; opening and
//! closing always play. Nothing runs while no sound is due.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{App, Global};
use irori_core::Paths;
use irori_core_io::json_store;
#[cfg(windows)]
use irori_services::audio::{CueGroup, begin_cue, stop_cues};
use irori_settings_schema::AchievementToastSound;
use irori_settings_schema::big_picture_prefs::{BigPicturePrefs, NavSounds, StartupIntroMode};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

const INTRO_VOICE_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/intro/voice.irw.zst"));
const INTRO_CHIME_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/intro/chime.irw.zst"));
const INTRO_WAV_MAGIC: &[u8; 4] = b"IRW1";
const INTRO_CACHE_TAG: &str = "intro-v4";

/// What a tactile console cue stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cue {
    /// The focus moved between items or keys.
    Move,
    /// Directional input hit the boundary of a shelf, list, or grid.
    Bump,
    /// Something opened or was confirmed.
    Confirm,
    /// Something closed or stepped back.
    Back,
    /// A tab or pane switched.
    Tab,
    /// Sidebar, Power Menu, Performance Studio, or Mod Store opened.
    MenuOpen,
    /// Sidebar, modal, or OSK closed.
    MenuClose,
    /// Virtual keyboard (OSK) or search bar opened.
    KeyboardOpen,
    /// A character, space, or shift key was pressed in the OSK.
    KeyboardKey,
    /// Backspace / delete inside the OSK.
    KeyboardBackspace,
    /// A setting toggle, stepper, slider, favorite, or filter changed value.
    Toggle,
    /// Launching a game.
    Launch,
    /// Common achievement unlocked toast chime (iiSU Bubble Marimba).
    Achievement,
    /// Rare (< 10%) achievement unlocked toast chime (iiSU Bubble Marimba fanfare).
    AchievementRare,
}

impl Cue {
    #[cfg(test)]
    pub const ALL: [Self; 14] = [
        Self::Move,
        Self::Bump,
        Self::Confirm,
        Self::Back,
        Self::Tab,
        Self::MenuOpen,
        Self::MenuClose,
        Self::KeyboardOpen,
        Self::KeyboardKey,
        Self::KeyboardBackspace,
        Self::Toggle,
        Self::Launch,
        Self::Achievement,
        Self::AchievementRare,
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Cue::Move => "move",
            Cue::Bump => "bump",
            Cue::Confirm => "confirm",
            Cue::Back => "back",
            Cue::Tab => "tab",
            Cue::MenuOpen => "menu-open",
            Cue::MenuClose => "menu-close",
            Cue::KeyboardOpen => "kb-open",
            Cue::KeyboardKey => "kb-key",
            Cue::KeyboardBackspace => "kb-back",
            Cue::Toggle => "toggle",
            Cue::Launch => "launch",
            Cue::Achievement => "achievement",
            Cue::AchievementRare => "achievement-rare",
        }
    }
}

/// Samples per second of the tones.
pub const RATE: u32 = 44_100;

/// Tactile console cues for `cue` in `style` at `gain` (`0.0..=1.0`), as 16-bit
/// mono samples at [`RATE`]. Empty for [`NavSounds::Off`].
pub fn samples(style: NavSounds, cue: Cue, gain: f32) -> Vec<i16> {
    crate::nav_sound_synth::synth_samples(style, cue, gain)
}

fn wav_header(rate: u32, data_len: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out
}

/// `samples` as a WAV file (PCM, mono, 16-bit, [`RATE`]).
pub fn wav(samples: &[i16]) -> Vec<u8> {
    let mut out = wav_header(RATE, (samples.len() * 2) as u32);
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Whether a cue at `now` plays, given the last one and whether a player is
/// still sounding: rapid repeatable cues (`Move`, `Bump`, `KeyboardKey`,
/// `KeyboardBackspace`, `Toggle`) enforce a short cooldown so held directions
/// or fast typing never stack audio processes; major cues always play.
pub fn should_play(cue: Cue, now: Instant, last: Option<Instant>, sounding: bool) -> bool {
    let gap = match cue {
        Cue::Move => Duration::from_millis(70),
        Cue::Bump => Duration::from_millis(145),
        Cue::KeyboardKey | Cue::KeyboardBackspace => Duration::from_millis(40),
        Cue::Toggle => Duration::from_millis(45),
        _ => return true,
    };
    !sounding && last.is_none_or(|at| now.saturating_duration_since(at) >= gap)
}

/// The cache file of a tone.
fn file(style: NavSounds, cue: Cue, volume: u32) -> PathBuf {
    let style = match style {
        NavSounds::Classic => "classic",
        _ => "soft",
    };
    Paths::get()
        .cache
        .join("bigpicture-sounds")
        .join(format!("nav7-{style}-{}-{volume}.wav", cue.id()))
}

/// Write the tone's file unless it is there.
fn ensure(path: &Path, style: NavSounds, cue: Cue, gain: f32) -> anyhow::Result<()> {
    if path.is_file() {
        return Ok(());
    }
    json_store::write_bytes(path, &wav(&samples(style, cue, gain)))
}

/// State shared by the cues of a session.
#[derive(Default)]
struct Player {
    last: Mutex<Option<Instant>>,
    /// A player process is still sounding.
    sounding: AtomicBool,
}

static PLAYER: Lazy<Player> = Lazy::new(Player::default);

/// The sound settings last seen, so a change plays a sample.
#[derive(Default)]
struct Previous(Option<(NavSounds, u32)>);

impl Global for Previous {}

/// Play a sample when the style or volume changes outside Big Picture, so
/// the choice can be heard. Call once.
pub fn install(cx: &mut App) {
    let Some(settings) = cx
        .try_global::<irori_ui::Models>()
        .map(|m| m.settings.clone())
    else {
        return;
    };
    let now = &settings.read(cx).app.big_picture;
    cx.set_global(Previous(Some((now.sounds, now.sound_volume))));
    cx.observe(&settings, |settings, cx| {
        let prefs = settings.read(cx).app.big_picture.clone();
        let key = (prefs.sounds, prefs.sound_volume);
        let changed = cx.global::<Previous>().0 != Some(key);
        if changed {
            cx.set_global(Previous(Some(key)));
            play_with(&prefs, Cue::Confirm, cx);
        }
    })
    .detach();
}

/// Keep the sound output awake for the cues that may follow, unless they are
/// off. Cheap enough for every input and mouse move.
pub fn warm(cx: &App) {
    if !cfg!(windows) {
        return;
    }
    let on = cx
        .try_global::<irori_ui::Models>()
        .is_some_and(|m| m.settings.read(cx).app.big_picture.sounds != NavSounds::Off);
    if on && !crate::is_test_mode() {
        irori_ui::audio::warm_cues();
    }
}

/// Play `cue` with the user's sound settings.
pub fn play(cue: Cue, cx: &App) {
    let Some(prefs) = cx
        .try_global::<irori_ui::Models>()
        .map(|m| m.settings.read(cx).app.big_picture.clone())
    else {
        return;
    };
    play_with(&prefs, cue, cx);
}

/// Play the V2 achievement unlock chime (`comum.wav` / `rara.wav` harmonic
/// synthesis, or the active sound pack's `achievement.wav` /
/// `achievement_rare.wav` when `sound` is
/// [`AchievementToastSound::PackOrChime`]). Plays on Desktop and Big Picture
/// alike regardless of `big_picture.sounds`.
pub fn play_achievement(rare: bool, sound: AchievementToastSound, cx: &App) {
    if crate::is_test_mode() || sound == AchievementToastSound::Off {
        return;
    }
    let Some(bp) = cx
        .try_global::<irori_ui::Models>()
        .map(|m| m.settings.read(cx).app.big_picture.clone())
    else {
        return;
    };
    let cue = if rare {
        Cue::AchievementRare
    } else {
        Cue::Achievement
    };
    let volume = bp.sound_volume.clamp(1, 100);
    let gain = intro_gain(volume);
    let allow_pack = sound == AchievementToastSound::PackOrChime;
    let custom_pack = allow_pack
        .then(|| {
            bp.custom_sound_pack
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|p| crate::nav_sound_pack::PackSoundSource::CustomFolder(PathBuf::from(p)))
                .or_else(crate::nav_sound_pack::active_sound_pack)
        })
        .flatten();
    let style = match bp.sounds {
        NavSounds::Classic => NavSounds::Classic,
        _ => NavSounds::Soft,
    };
    let backend = irori_ui::backend(cx);
    let blocking = backend.clone();
    #[cfg(windows)]
    let request = begin_cue(CueGroup::Navigation);
    backend.spawn(async move {
        let resolved = blocking
            .spawn_blocking(move || -> anyhow::Result<PathBuf> {
                if let Some(source) = custom_pack.as_ref() {
                    match crate::nav_sound_pack::resolve_scaled_pack_cue(
                        &Paths::get().cache,
                        source,
                        cue,
                        volume,
                    ) {
                        Ok(Some(scaled)) => return Ok(scaled),
                        Ok(None) => {}
                        Err(e) => {
                            tracing::warn!("ignoring invalid achievement pack cue {cue:?}: {e:#}")
                        }
                    }
                }
                let path = file(style, cue, volume);
                ensure(&path, style, cue, gain)?;
                Ok(path)
            })
            .await;
        match resolved {
            #[cfg(not(windows))]
            Ok(Ok(path)) => sound_file(&path).await,
            #[cfg(windows)]
            Ok(Ok(path)) => {
                if let Err(e) = blocking
                    .spawn_blocking(move || request.play_file(&path))
                    .await
                {
                    tracing::debug!("achievement sound: {e}");
                }
            }
            Ok(Err(e)) => tracing::debug!("achievement sound: {e:#}"),
            Err(e) => tracing::debug!("achievement sound: {e}"),
        }
    });
}

/// Immediately stop any active Big Picture navigation or intro sound playback
/// so Windows file handles are released before trial discard or pack uninstall.
pub fn stop_active_playback_immediate() {
    PLAYER.sounding.store(false, Ordering::Relaxed);
    #[cfg(windows)]
    {
        stop_cues(CueGroup::Navigation);
        stop_cues(CueGroup::Intro);
    }
}

fn play_with(prefs: &BigPicturePrefs, cue: Cue, cx: &App) {
    if crate::is_test_mode() || prefs.sounds == NavSounds::Off {
        return;
    }
    let now = Instant::now();
    {
        let mut last = PLAYER.last.lock();
        if !should_play(cue, now, *last, PLAYER.sounding.load(Ordering::Relaxed)) {
            return;
        }
        *last = Some(now);
    }
    let (style, volume, gain, custom_pack) = (
        prefs.sounds,
        prefs.sound_volume.clamp(1, 100),
        prefs.sound_gain(),
        prefs
            .custom_sound_pack
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|p| crate::nav_sound_pack::PackSoundSource::CustomFolder(PathBuf::from(p)))
            .or_else(crate::nav_sound_pack::active_sound_pack),
    );
    let backend = irori_ui::backend(cx);
    let blocking = backend.clone();
    #[cfg(windows)]
    let request = begin_cue(CueGroup::Navigation);
    PLAYER.sounding.store(true, Ordering::Relaxed);
    backend.spawn(async move {
        let resolved = blocking
            .spawn_blocking(move || -> anyhow::Result<PathBuf> {
                if let Some(source) = custom_pack.as_ref() {
                    match crate::nav_sound_pack::resolve_scaled_pack_cue(
                        &Paths::get().cache,
                        source,
                        cue,
                        volume,
                    ) {
                        Ok(Some(scaled)) => return Ok(scaled),
                        Ok(None) => {}
                        Err(e) => tracing::warn!("ignoring invalid pack cue {cue:?}: {e:#}"),
                    }
                }
                let path = file(style, cue, volume);
                ensure(&path, style, cue, gain)?;
                Ok(path)
            })
            .await;
        match resolved {
            #[cfg(not(windows))]
            Ok(Ok(path)) => sound_file(&path).await,
            #[cfg(windows)]
            Ok(Ok(path)) => {
                if let Err(e) = blocking
                    .spawn_blocking(move || request.play_file(&path))
                    .await
                {
                    tracing::debug!("navigation sound: {e}");
                }
            }
            Ok(Err(e)) => tracing::debug!("navigation sound: {e:#}"),
            Err(e) => tracing::debug!("navigation sound: {e}"),
        }
        PLAYER.sounding.store(false, Ordering::Relaxed);
    });
}

/// The program that plays a WAV file here, found once.
#[cfg(not(windows))]
fn player() -> Option<&'static Path> {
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
async fn sound_file(path: &Path) {
    use irori_core::cmd_spec::CommandSpec;
    use irori_core_io::process::{self, RunOptions};
    let Some(program) = player() else {
        return;
    };
    let quiet = program
        .file_name()
        .is_some_and(|name| name == "aplay")
        .then_some("-q");
    let end_opts = cfg!(all(unix, not(target_os = "macos"))).then_some("--");
    let spec = CommandSpec::new(program)
        .args(quiet)
        .args(end_opts)
        .arg(path);
    if let Err(e) = process::run(&spec, RunOptions::default()).await {
        tracing::debug!("navigation sound: {e:#}");
    }
}

/// Handle to a playing startup boot jingle; dropping or calling [`Self::stop`]
/// terminates playback immediately so skipping the splash cuts the audio.
pub struct IntroAudioHandle {
    #[cfg(windows)]
    active: bool,
    #[cfg(not(windows))]
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
}

impl IntroAudioHandle {
    pub fn stop(&mut self) {
        #[cfg(not(windows))]
        if let Some(tx) = self.cancel.take() {
            let _ = tx.send(());
        }
        #[cfg(windows)]
        if std::mem::take(&mut self.active) {
            stop_cues(CueGroup::Intro);
        }
    }
}

impl Drop for IntroAudioHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Perceptual volume curve for the startup jingle so default `sound_volume = 40`
/// plays at a comfortable level while still honoring quiet and full-volume prefs.
pub fn intro_gain(sound_volume: u32) -> f32 {
    let linear = sound_volume.clamp(1, 100) as f32 / 100.0;
    linear.sqrt().clamp(0.10, 1.0)
}

/// Decompress the bundled delta-plane startup audio for `mode`, scale its
/// 16-bit PCM samples by `gain` (`0.0..=1.0`), and emit a standard RIFF WAVE.
/// Returns `None` for silent modes.
pub fn intro_wav_bytes(mode: StartupIntroMode, gain: f32) -> anyhow::Result<Option<Vec<u8>>> {
    let compressed = match mode {
        StartupIntroMode::VoiceAndChime => INTRO_VOICE_ZST,
        StartupIntroMode::ChimeOnly => INTRO_CHIME_ZST,
        StartupIntroMode::VisualOnly | StartupIntroMode::Off => return Ok(None),
    };
    let encoded = zstd::stream::decode_all(compressed)?;
    decode_delta_planes_to_wav(&encoded, gain).map(Some)
}

/// Reconstruct a mono 16-bit RIFF WAVE from an `IRW1` delta-plane buffer while
/// applying `gain` (`0.0..=1.0`) in a single pass.
pub fn decode_delta_planes_to_wav(encoded: &[u8], gain: f32) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        encoded.len() >= 12 && &encoded[0..4] == INTRO_WAV_MAGIC,
        "invalid intro audio header"
    );
    let rate = u32::from_le_bytes([encoded[4], encoded[5], encoded[6], encoded[7]]);
    let n = u32::from_le_bytes([encoded[8], encoded[9], encoded[10], encoded[11]]) as usize;
    anyhow::ensure!(encoded.len() >= 12 + n * 2, "truncated intro audio payload");

    let g = gain.clamp(0.0, 1.0);
    let hi = &encoded[12..12 + n];
    let lo = &encoded[12 + n..12 + n * 2];

    let mut out = wav_header(rate, (n * 2) as u32);

    let mut prev: i16 = 0;
    for i in 0..n {
        let zz = (u16::from(hi[i]) << 8) | u16::from(lo[i]);
        let delta = ((zz >> 1) as i16) ^ -((zz & 1) as i16);
        prev = prev.wrapping_add(delta);
        let scaled = if (g - 1.0).abs() < f32::EPSILON {
            prev
        } else {
            (f32::from(prev) * g)
                .round()
                .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
        };
        out.extend_from_slice(&scaled.to_le_bytes());
    }
    Ok(out)
}

fn intro_override_path() -> PathBuf {
    Paths::get().config.join("bigpicture").join("intro.wav")
}

fn intro_cache_path(mode: StartupIntroMode, volume: u32) -> PathBuf {
    let tag = match mode {
        StartupIntroMode::ChimeOnly => "chime",
        _ => "voice",
    };
    Paths::get()
        .cache
        .join("bigpicture-sounds")
        .join(format!("{INTRO_CACHE_TAG}-{tag}-{volume}.wav"))
}

/// Resolve or materialize the startup intro WAV on disk so playback starts with
/// zero decode/write delay once the fullscreen lead-in ends. Warm launches
/// return immediately without `spawn_blocking`.
pub async fn prepare_intro_path(
    mode: StartupIntroMode,
    volume: u32,
    backend: irori_services::Backend,
) -> Option<PathBuf> {
    if crate::is_test_mode() || matches!(mode, StartupIntroMode::VisualOnly | StartupIntroMode::Off)
    {
        return None;
    }
    let custom = intro_override_path();
    if custom.is_file() {
        return Some(custom);
    }
    let volume = volume.clamp(1, 100);
    if let Some(pack_source) = crate::nav_sound_pack::active_sound_pack() {
        let pack_backend = backend.clone();
        if let Ok(Ok(Some(pack_intro))) = pack_backend
            .spawn_blocking(move || {
                crate::nav_sound_pack::resolve_scaled_pack_intro(
                    &Paths::get().cache,
                    &pack_source,
                    volume,
                )
            })
            .await
        {
            return Some(pack_intro);
        }
    }
    let cached = intro_cache_path(mode, volume);
    if cached.is_file() {
        return Some(cached);
    }
    let gain = intro_gain(volume);
    let path_for_write = cached.clone();
    match backend
        .spawn_blocking(move || -> anyhow::Result<Option<PathBuf>> {
            let Some(bytes) = intro_wav_bytes(mode, gain)? else {
                return Ok(None);
            };
            json_store::write_bytes(&path_for_write, &bytes)?;
            Ok(Some(path_for_write))
        })
        .await
    {
        Ok(Ok(path)) => path,
        Ok(Err(e)) => {
            tracing::debug!("startup intro prepare: {e:#}");
            None
        }
        Err(e) => {
            tracing::debug!("startup intro prepare: {e}");
            None
        }
    }
}

/// Spawn the OS player immediately on an already-prepared WAV path, returning
/// a handle that stops playback when dropped or cancelled.
pub fn play_prepared_intro(path: PathBuf, cx: &App) -> Option<IntroAudioHandle> {
    if crate::is_test_mode() {
        return None;
    }
    let backend = irori_ui::backend(cx);
    #[cfg(windows)]
    {
        let request = begin_cue(CueGroup::Intro);
        backend.spawn_blocking(move || request.play_file(&path));
        Some(IntroAudioHandle { active: true })
    }
    #[cfg(not(windows))]
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        backend.spawn(async move {
            play_intro_cancellable(&path, rx).await;
        });
        Some(IntroAudioHandle { cancel: Some(tx) })
    }
}

#[cfg(not(windows))]
async fn play_intro_cancellable(path: &Path, cancel: tokio::sync::oneshot::Receiver<()>) {
    let Some(program) = player() else {
        return;
    };
    let mut child = match irori_ui::audio::spawn_audio_player(program, path) {
        Ok(child) => child,
        Err(e) => {
            tracing::debug!("startup intro audio spawn: {e:#}");
            return;
        }
    };
    tokio::select! {
        _ = child.wait() => {}
        _ = cancel => {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tones_are_short_quiet_and_start_and_end_softly() {
        for style in [NavSounds::Soft, NavSounds::Classic] {
            for cue in Cue::ALL {
                let s = samples(style, cue, 1.0);
                assert!(!s.is_empty());
                let max_samples = match cue {
                    Cue::Launch => (RATE as usize * 45) / 100,
                    Cue::Achievement | Cue::AchievementRare => (RATE as usize * 18) / 10,
                    _ => RATE as usize / 5,
                };
                assert!(
                    s.len() < max_samples,
                    "{style:?} {cue:?}: {} samples",
                    s.len()
                );
                let peak = s.iter().map(|v| v.unsigned_abs()).max().unwrap();
                let max_peak = if matches!(cue, Cue::Achievement | Cue::AchievementRare) {
                    ((u32::from(i16::MAX as u16) * 3) / 4) as u16
                } else {
                    i16::MAX as u16 / 2
                };
                assert!(peak < max_peak, "{style:?} {cue:?}: {peak}");
                assert!(s[0].unsigned_abs() < 200 && s[s.len() - 1].unsigned_abs() < 200);
            }
        }
        assert!(samples(NavSounds::Off, Cue::Move, 1.0).is_empty());
        let loud = samples(NavSounds::Soft, Cue::Tab, 1.0);
        let quiet = samples(NavSounds::Soft, Cue::Tab, 0.25);
        let peak = |s: &[i16]| s.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(peak(&quiet) * 3 < peak(&loud));
    }

    #[test]
    fn wav_files_have_a_correct_header() {
        let file = wav(&[0, 1000, -1000]);
        assert_eq!(&file[0..4], b"RIFF");
        assert_eq!(&file[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(file[4..8].try_into().unwrap()), 36 + 6);
        assert_eq!(u32::from_le_bytes(file[24..28].try_into().unwrap()), RATE);
        assert_eq!(&file[36..40], b"data");
        assert_eq!(file.len(), 44 + 6);
    }

    #[test]
    fn held_moves_do_not_stack_tones() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        assert!(should_play(Cue::Move, t0, None, false));
        assert!(!should_play(Cue::Move, ms(30), Some(t0), false), "too soon");
        assert!(
            !should_play(Cue::Move, ms(200), Some(t0), true),
            "still sounding"
        );
        assert!(should_play(Cue::Move, ms(200), Some(t0), false));
        assert!(
            should_play(Cue::Confirm, ms(1), Some(t0), true),
            "opening always plays"
        );
    }

    #[test]
    fn bundled_intro_audio_decompresses_and_scales_cleanly() {
        assert!(
            intro_wav_bytes(StartupIntroMode::VisualOnly, 0.8)
                .unwrap()
                .is_none()
        );
        assert!(
            intro_wav_bytes(StartupIntroMode::Off, 0.8)
                .unwrap()
                .is_none()
        );

        let full = intro_wav_bytes(StartupIntroMode::VoiceAndChime, 1.0)
            .unwrap()
            .expect("voice wav");
        let half = intro_wav_bytes(StartupIntroMode::VoiceAndChime, 0.5)
            .unwrap()
            .expect("scaled voice wav");
        let chime = intro_wav_bytes(StartupIntroMode::ChimeOnly, 0.7)
            .unwrap()
            .expect("chime wav");

        for buf in [&full, &half, &chime] {
            assert_eq!(&buf[0..4], b"RIFF");
            assert_eq!(&buf[8..12], b"WAVE");
            assert!(buf.len() > 10_000);
        }

        let peak = |buf: &[u8]| -> u16 {
            buf[44..]
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
                .max()
                .unwrap_or(0)
        };
        let p_full = peak(&full);
        let p_half = peak(&half);
        assert!(p_full > 15_000, "full intro should be clearly audible");
        assert!(
            (p_half as i32 - (p_full / 2) as i32).abs() <= 4,
            "half gain should halve peak: full={p_full}, half={p_half}"
        );

        // Malformed or short buffers must return an error cleanly without panicking.
        assert!(decode_delta_planes_to_wav(b"not a wav", 0.5).is_err());
    }

    #[test]
    fn v2_achievement_chimes_match_duration_and_rare_has_longer_harmonic_tail() {
        let common = samples(NavSounds::Soft, Cue::Achievement, 1.0);
        let rare = samples(NavSounds::Soft, Cue::AchievementRare, 1.0);
        assert_eq!(common.len(), (RATE as usize * 1750) / 1000);
        assert_eq!(rare.len(), (RATE as usize * 1750) / 1000);

        let peak = |s: &[i16]| {
            s.iter()
                .map(|v| u32::from(v.unsigned_abs()))
                .max()
                .unwrap_or(0)
        };
        let p_common = peak(&common);
        let p_rare = peak(&rare);
        assert!(p_common > 2_000, "common chime must be audible: {p_common}");
        assert!(
            p_rare > p_common,
            "rare chime must peak above common (v2.js 5 partials vs 3): rare={p_rare} common={p_common}"
        );

        // Compare sustained tail energy between 0.7 s and 1.4 s (rare decays over 1.6 s vs 0.8 s).
        let tail_start = (RATE as usize * 700) / 1000;
        let tail_end = (RATE as usize * 1400) / 1000;
        let tail_rms = |s: &[i16]| -> f64 {
            let sum: f64 = s[tail_start..tail_end]
                .iter()
                .map(|&v| f64::from(v) * f64::from(v))
                .sum();
            (sum / (tail_end - tail_start) as f64).sqrt()
        };
        assert!(
            tail_rms(&rare) > tail_rms(&common) * 4.0,
            "rare chime must sustain much longer than common: rare={} common={}",
            tail_rms(&rare),
            tail_rms(&common)
        );
    }
}
