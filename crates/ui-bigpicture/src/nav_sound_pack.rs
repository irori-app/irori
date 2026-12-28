//! Declarative pack and custom UI sound pack resolution, `wav_guard`
//! validation, pre-scaled WAV gain caching (installed vs trial cache roots),
//! and immediate cache/handle teardown (`invalidate_sound_pack_cache`).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use irori_packs::wav_guard::{MAX_CUE_WAV_BYTES, MAX_INTRO_WAV_BYTES, WavKind, validate_wav_bytes};
use irori_services_media_tuning::{
    SoundCacheTarget, ensure_scaled_wav_cache, flush_scaled_sound_cache, read_bounded_sound_file,
    resolve_pack_sound_dir, resolve_sound_pack_cue,
};
use once_cell::sync::Lazy;
use parking_lot::RwLock;

use crate::nav_sound::{Cue, intro_gain};

/// Source of pack navigation cues and optional `sounds/intro.wav`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackSoundSource {
    /// Installed declarative pack (`<data>/packs/<pack_id>`), scaled into
    /// `<cache>/bigpicture-sounds/scaled/<pack_id>/`.
    InstalledPack { pack_id: String, pack_dir: PathBuf },
    /// Active trial pack (`<cache>/pack-trials/<trial_id>`), scaled into
    /// `<cache>/pack-trials/<trial_id>/scaled-sounds/`.
    TrialPack { trial_id: String, pack_dir: PathBuf },
    /// Legacy standalone AudioLoader / custom folder (`customSoundPack`),
    /// scaled into `<cache>/bigpicture-sounds/scaled/custom/`.
    CustomFolder(PathBuf),
}

impl PackSoundSource {
    /// Cache target separating installed packs from trials.
    pub fn cache_target(&self) -> SoundCacheTarget {
        match self {
            Self::InstalledPack { pack_id, .. } => SoundCacheTarget::InstalledPack(pack_id.clone()),
            Self::TrialPack { trial_id, .. } => SoundCacheTarget::TrialPack(trial_id.clone()),
            Self::CustomFolder(_) => SoundCacheTarget::CustomFolder,
        }
    }

    /// Effective directory scanned for WAV files (`<pack_dir>/sounds` if
    /// present, otherwise `<pack_dir>`).
    pub fn sound_dir(&self) -> PathBuf {
        match self {
            Self::InstalledPack { pack_dir, .. } | Self::TrialPack { pack_dir, .. } => {
                resolve_pack_sound_dir(pack_dir)
            }
            Self::CustomFolder(dir) => resolve_pack_sound_dir(dir),
        }
    }
}

static ACTIVE_SOUND_PACK: Lazy<RwLock<Option<PackSoundSource>>> = Lazy::new(|| RwLock::new(None));

/// Install or clear the active declarative sound pack source.
pub fn set_active_sound_pack(source: Option<PackSoundSource>) {
    *ACTIVE_SOUND_PACK.write() = source;
}

/// Return the active declarative sound pack source, if any.
pub fn active_sound_pack() -> Option<PackSoundSource> {
    ACTIVE_SOUND_PACK.read().clone()
}

/// Ordered candidate filenames for each [`Cue`]: Irori native names first,
/// then Steam Deck AudioLoader pack names.
pub fn candidate_names(cue: Cue) -> &'static [&'static str] {
    match cue {
        Cue::Move => &["move.wav", "deck_ui_navigation.wav", "nav.wav"],
        Cue::Bump => &[
            "bump.wav",
            "deck_ui_bumper_end_02.wav",
            "deck_ui_bumper_end_01.wav",
        ],
        Cue::Confirm => &[
            "confirm.wav",
            "deck_ui_misc_01.wav",
            "deck_ui_default_activation.wav",
        ],
        Cue::Back => &[
            "back.wav",
            "deck_ui_misc_08.wav",
            "deck_ui_side_menu_fly_out.wav",
        ],
        Cue::Tab => &["tab.wav", "deck_ui_tab_transition_01.wav"],
        Cue::MenuOpen => &[
            "open.wav",
            "menu-open.wav",
            "deck_ui_show_modal.wav",
            "deck_ui_side_menu_fly_in.wav",
        ],
        Cue::MenuClose => &[
            "close.wav",
            "menu-close.wav",
            "deck_ui_hide_modal.wav",
            "deck_ui_side_menu_fly_out.wav",
        ],
        Cue::KeyboardOpen => &["kb-open.wav", "open.wav", "deck_ui_show_modal.wav"],
        Cue::KeyboardKey => &["kb-key.wav", "deck_ui_typing.wav", "move.wav"],
        Cue::KeyboardBackspace => &["kb-back.wav", "deck_ui_bumper_end_02.wav", "back.wav"],
        Cue::Toggle => &[
            "toggle.wav",
            "deck_ui_switch_toggle_on.wav",
            "deck_ui_misc_01.wav",
        ],
        Cue::Launch => &["launch.wav", "deck_ui_launch_game.wav", "confirm.wav"],
    }
}

/// Resolve an unscaled cue path inside `dir` (legacy helper kept compatible).
pub fn resolve_custom_cue(dir: &Path, cue: Cue) -> Option<PathBuf> {
    resolve_sound_pack_cue(dir, candidate_names(cue))
}

/// Resolve, validate via [`validate_wav_bytes`] (`WavKind::Cue`), and write a
/// gain-scaled WAV cache file for `cue` from `source` under `cache_root`.
///
/// Installed packs write to `<cache_root>/bigpicture-sounds/scaled/<pack_id>/`;
/// trial packs write to `<cache_root>/pack-trials/<trial_id>/scaled-sounds/`.
pub fn resolve_scaled_pack_cue(
    cache_root: &Path,
    source: &PackSoundSource,
    cue: Cue,
    volume: u32,
) -> Result<Option<PathBuf>> {
    let dir = source.sound_dir();
    let Some(raw_path) = resolve_sound_pack_cue(&dir, candidate_names(cue)) else {
        return Ok(None);
    };
    let bytes = read_bounded_sound_file(&raw_path, MAX_CUE_WAV_BYTES)
        .with_context(|| format!("read pack cue {}", raw_path.display()))?;
    validate_wav_bytes(&bytes, WavKind::Cue)
        .with_context(|| format!("validate pack cue {}", raw_path.display()))?;
    let vol = volume.clamp(1, 100);
    let gain = vol as f32 / 100.0;
    let scaled = ensure_scaled_wav_cache(
        cache_root,
        &source.cache_target(),
        cue.id(),
        &bytes,
        vol,
        gain,
    )?;
    Ok(Some(scaled))
}

/// Resolve, validate via [`validate_wav_bytes`] (`WavKind::Intro`), and write
/// a gain-scaled WAV cache file for `sounds/intro.wav` from `source`.
pub fn resolve_scaled_pack_intro(
    cache_root: &Path,
    source: &PackSoundSource,
    volume: u32,
) -> Result<Option<PathBuf>> {
    let dir = source.sound_dir();
    let Some(raw_path) = resolve_sound_pack_cue(&dir, &["intro.wav"]) else {
        return Ok(None);
    };
    let bytes = read_bounded_sound_file(&raw_path, MAX_INTRO_WAV_BYTES)
        .with_context(|| format!("read pack intro {}", raw_path.display()))?;
    validate_wav_bytes(&bytes, WavKind::Intro)
        .with_context(|| format!("validate pack intro {}", raw_path.display()))?;
    let vol = volume.clamp(1, 100);
    let gain = intro_gain(vol);
    let scaled = ensure_scaled_wav_cache(
        cache_root,
        &source.cache_target(),
        "intro",
        &bytes,
        vol,
        gain,
    )?;
    Ok(Some(scaled))
}

/// Register once for all removal paths, including packs that have never
/// been previewed. Installed WAV caches are removed on the uninstall worker.
/// Trial caches live under the staged folder and are removed with it.
pub fn install_teardown(service: &irori_packs::PacksService) {
    use irori_packs::{PackTeardownHooks, TeardownTarget};
    use std::sync::Arc;
    service.set_teardown_hooks(PackTeardownHooks {
        stop_pack_ambient_immediate: Some(Arc::new(|_| {
            crate::pack_ambient::stop_pack_ambient_immediate()
        })),
        stop_nav_sound_immediate: Some(Arc::new(|_| {
            crate::nav_sound::stop_active_playback_immediate()
        })),
        invalidate_sound_caches: Some(Arc::new(|target| {
            if let TeardownTarget::Installed { pack_id, .. } = target {
                let scope = SoundCacheTarget::InstalledPack(pack_id.clone());
                if let Err(e) = flush_scaled_sound_cache(&irori_core::Paths::get().cache, &scope) {
                    tracing::warn!("could not remove scaled pack sounds: {e:#}");
                }
            } else {
                irori_services_media_tuning::invalidate_sound_pack_cache();
            }
        })),
        ..Default::default()
    });
}

/// Stop playback and release the in-memory selection. A/B comparison must
/// not recursively delete unrelated packs' fingerprinted WAVs on the UI thread.
/// Removal uses the targeted cleanup function on the worker.
pub fn invalidate_sound_pack_cache() {
    crate::nav_sound::stop_active_playback_immediate();
    crate::pack_ambient::stop_pack_ambient_immediate();
    irori_services_media_tuning::invalidate_sound_pack_cache();
}

/// Tear down audio handles and flush the scaled WAV cache for a specific
/// `target` under `cache_root` (used for deterministic trial/uninstall cleanup
/// and offline tests).
pub fn invalidate_sound_pack_cache_for(cache_root: &Path, target: &SoundCacheTarget) -> Result<()> {
    crate::nav_sound::stop_active_playback_immediate();
    crate::pack_ambient::stop_pack_ambient_immediate();
    flush_scaled_sound_cache(cache_root, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm16_wav(frames: usize, amplitude: i16) -> Vec<u8> {
        let data_len = (frames * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&44_100u32.to_le_bytes());
        out.extend_from_slice(&(44_100u32 * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let s = if i % 2 == 0 { amplitude } else { -amplitude };
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn every_cue_has_irori_and_audioloader_candidates() {
        for cue in Cue::ALL {
            assert!(candidate_names(cue).len() >= 2, "{cue:?}");
        }
    }

    #[test]
    fn separates_installed_vs_trial_scaled_caches_and_flushes_on_invalidate() {
        let tmp = tempfile::tempdir().unwrap();
        let cache_root = tmp.path().join("cache");
        let installed_pack = tmp.path().join("packs/community.ember");
        let trial_pack = tmp.path().join("trials/trial-99");
        std::fs::create_dir_all(installed_pack.join("sounds")).unwrap();
        std::fs::create_dir_all(trial_pack.join("sounds")).unwrap();

        let cue_wav = pcm16_wav(2_205, 16_000); // 0.05 s
        let intro_wav = pcm16_wav(44_100, 20_000); // 1.0 s
        std::fs::write(installed_pack.join("sounds/move.wav"), &cue_wav).unwrap();
        std::fs::write(installed_pack.join("sounds/intro.wav"), &intro_wav).unwrap();
        std::fs::write(trial_pack.join("sounds/deck_ui_navigation.wav"), &cue_wav).unwrap();

        let installed_src = PackSoundSource::InstalledPack {
            pack_id: "community.ember".into(),
            pack_dir: installed_pack.clone(),
        };
        let trial_src = PackSoundSource::TrialPack {
            trial_id: "trial-99".into(),
            pack_dir: trial_pack.clone(),
        };

        let inst_cue = resolve_scaled_pack_cue(&cache_root, &installed_src, Cue::Move, 50)
            .unwrap()
            .expect("installed cue");
        let trial_cue = resolve_scaled_pack_cue(&cache_root, &trial_src, Cue::Move, 50)
            .unwrap()
            .expect("trial cue");
        let inst_intro = resolve_scaled_pack_intro(&cache_root, &installed_src, 50)
            .unwrap()
            .expect("installed intro");

        assert!(
            inst_cue.starts_with(
                cache_root
                    .join("bigpicture-sounds")
                    .join("scaled")
                    .join("community.ember")
            )
        );
        assert!(
            inst_intro.starts_with(
                cache_root
                    .join("bigpicture-sounds")
                    .join("scaled")
                    .join("community.ember")
            )
        );
        assert!(
            trial_cue.starts_with(
                cache_root
                    .join("pack-trials")
                    .join("trial-99")
                    .join("scaled-sounds")
            )
        );
        assert!(inst_cue.is_file() && inst_intro.is_file() && trial_cue.is_file());

        // Invalidating the trial target removes only the trial's scaled-sounds dir.
        invalidate_sound_pack_cache_for(&cache_root, &trial_src.cache_target()).unwrap();
        assert!(!trial_cue.exists());
        assert!(inst_cue.is_file());

        // Invalidating the installed pack removes its scaled dir too.
        invalidate_sound_pack_cache_for(&cache_root, &installed_src.cache_target()).unwrap();
        assert!(!inst_cue.exists());
        assert!(!inst_intro.exists());
    }

    #[test]
    fn wav_guard_rejects_invalid_cue_and_intro_wavs() {
        let tmp = tempfile::tempdir().unwrap();
        let cache_root = tmp.path().join("cache");
        let pack_dir = tmp.path().join("pack");
        std::fs::create_dir_all(pack_dir.join("sounds")).unwrap();

        // Non-WAV garbage for cue and > 5s WAV for intro must fail validation.
        std::fs::write(pack_dir.join("sounds/move.wav"), b"not a wav file").unwrap();
        std::fs::write(pack_dir.join("sounds/intro.wav"), b"RIFFbad").unwrap();

        let src = PackSoundSource::InstalledPack {
            pack_id: "community.badwav".into(),
            pack_dir,
        };
        assert!(resolve_scaled_pack_cue(&cache_root, &src, Cue::Move, 40).is_err());
        assert!(resolve_scaled_pack_intro(&cache_root, &src, 40).is_err());
    }
}
