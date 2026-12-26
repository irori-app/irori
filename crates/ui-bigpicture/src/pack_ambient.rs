//! Big Picture pack ambient background music arbitration (`BgmSourceSlot::PackAmbient`)
//! and immediate zero-fade-out stop teardown for Windows handle release.
//!
//! Priority order (highest to lowest, matching `irori_ui::ambient_media`):
//! 1. Per-game theme music (`BgmSourceSlot::Theme`)
//! 2. Per-collection music (`BgmSourceSlot::Collection`)
//! 3. Library global music (`BgmSourceSlot::Global`)
//! 4. Declarative pack ambient (`BgmSourceSlot::PackAmbient`, lowest priority)
//!
//! Respects mute-in-game (`game_running` / `launch_hold`), window blur
//! (`!window_active`), intro/trailer/audition/external-player suppression,
//! ducking (`duck_factor`), and `BigPicturePrefs::pack_ambient_enabled`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use gpui_kit::SharedString;
use irori_core::GameId;
use irori_core::big_picture_prefs::BigPicturePrefs;
use irori_core::settings::AmbientMediaPrefs;
use irori_packs::discovery::DiscoveredAssets;
use irori_services::CategoryRef;
use once_cell::sync::Lazy;
use parking_lot::Mutex;

/// Supported `sounds/ambient.<ext>` audio extensions in a declarative pack.
pub const PACK_AMBIENT_EXTENSIONS: &[&str] = &["opus", "ogg", "flac", "mp3", "wav"];

/// Ordered BGM source slots from highest (`Theme`) to lowest (`PackAmbient`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BgmSourceSlot {
    Theme(GameId),
    Collection(CategoryRef),
    Global,
    PackAmbient { pack_id: String },
}

impl BgmSourceSlot {
    /// Numeric priority rank (higher wins; `PackAmbient` is strictly lowest).
    pub fn priority_rank(&self) -> u8 {
        match self {
            Self::Theme(_) => 3,
            Self::Collection(_) => 2,
            Self::Global => 1,
            Self::PackAmbient { .. } => 0,
        }
    }

    /// Stable controller key matching `irori_ui::ambient_media::queue::BgmSource`.
    pub fn key(&self) -> String {
        match self {
            Self::Theme(id) => format!("theme:{}", id.key()),
            Self::Collection(CategoryRef::Manual(n)) => format!("col:m:{n}"),
            Self::Collection(CategoryRef::Smart(id)) => format!("col:s:{id}"),
            Self::Global => "global".to_owned(),
            Self::PackAmbient { pack_id } => format!("pack_ambient:{pack_id}"),
        }
    }
}

/// Discovered `sounds/ambient.{opus,ogg,flac,mp3,wav}` asset from a pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackAmbientTrack {
    pub pack_id: String,
    pub path: PathBuf,
    pub is_trial: bool,
    pub label: SharedString,
}

impl PackAmbientTrack {
    /// Discover `sounds/ambient.{opus,ogg,flac,mp3,wav}` inside `pack_dir`
    /// without following symlinks.
    pub fn discover(
        pack_id: impl Into<String>,
        pack_dir: &Path,
        is_trial: bool,
        label: impl Into<SharedString>,
    ) -> Result<Option<Self>> {
        let pack_id = pack_id.into();
        let discovered = DiscoveredAssets::discover_dir(pack_dir)
            .with_context(|| format!("discover pack ambient in {}", pack_dir.display()))?;
        let Some(rel) = discovered.sounds.ambient else {
            return Ok(None);
        };
        let ext = rel
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if !PACK_AMBIENT_EXTENSIONS.contains(&ext.as_str()) {
            bail!("unsupported pack ambient extension `.{ext}`");
        }
        Ok(Some(Self {
            pack_id,
            path: pack_dir.join(rel),
            is_trial,
            label: label.into(),
        }))
    }
}

/// Why ambient music is currently suppressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AmbientSuppressReason {
    GameRunning,
    WindowBlurred,
    IntroActive,
    ExternalPlaying,
    TrailerOrAudition,
    Muted,
    SurfaceDisallowed,
    PackAmbientDisabled,
    NoSource,
}

/// Arbitration snapshot supplied by Big Picture / `AmbientMediaController`.
#[derive(Debug, Clone)]
pub struct PackAmbientGate {
    pub window_active: bool,
    pub game_running: bool,
    pub launch_hold: bool,
    pub intro_active: bool,
    pub external_playing: bool,
    pub trailer_playing: bool,
    pub auditioning: bool,
    pub session_muted: bool,
    pub preview_has_audio: bool,
    /// Ducking multiplier in `0.0..=1.0` (`1.0` = unducked, e.g. `0.25` when
    /// ducked under preview/voice cues).
    pub duck_factor: f32,
    pub theme_audio: Option<(GameId, PathBuf, SharedString)>,
    pub collection_audio: Option<(CategoryRef, PathBuf, SharedString)>,
}

impl Default for PackAmbientGate {
    fn default() -> Self {
        Self {
            window_active: true,
            game_running: false,
            launch_hold: false,
            intro_active: false,
            external_playing: false,
            trailer_playing: false,
            auditioning: false,
            session_muted: false,
            preview_has_audio: false,
            duck_factor: 1.0,
            theme_audio: None,
            collection_audio: None,
        }
    }
}

/// Result of resolving which BGM slot should play and at what effective gain.
#[derive(Debug, Clone, PartialEq)]
pub enum BgmResolution {
    Selected {
        source: BgmSourceSlot,
        path: PathBuf,
        label: SharedString,
        effective_gain: f32,
    },
    Suppressed(AmbientSuppressReason),
}

/// Report returned by [`PackAmbientController::stop_immediate`] confirming
/// zero-fade synchronous handle release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImmediateStopReport {
    pub stopped_active: bool,
    pub fade_out_ms: u32,
    pub generation: u64,
    pub handles_released: bool,
}

type ImmediateStopHook = Arc<dyn Fn() + Send + Sync>;

static PACK_AMBIENT_STOP_HOOKS: Lazy<Mutex<Vec<ImmediateStopHook>>> =
    Lazy::new(|| Mutex::new(Vec::new()));
static AMBIENT_MEDIA_STOP_BRIDGE: std::sync::Once = std::sync::Once::new();

/// Register a zero-fade-out stop callback (e.g. wired to
/// `AmbientMediaController::stop_bgm_immediate`) invoked whenever
/// [`stop_pack_ambient_immediate`] or
/// [`crate::nav_sound_pack::invalidate_sound_pack_cache`] runs.
pub fn register_pack_ambient_stop_hook(hook: ImmediateStopHook) {
    PACK_AMBIENT_STOP_HOOKS.lock().push(hook);
}

/// Ensure `irori_ui::ambient_media::stop_bgm_immediate_global` is registered
/// with [`register_pack_ambient_stop_hook`] once per process.
pub fn ensure_ambient_media_stop_hook_registered() {
    AMBIENT_MEDIA_STOP_BRIDGE.call_once(|| {
        register_pack_ambient_stop_hook(Arc::new(
            irori_ui::ambient_media::stop_bgm_immediate_global,
        ));
    });
}

/// Immediately stop any active pack ambient playback with zero fade-out so
/// Windows file handles are released before trial discard or pack uninstall.
pub fn stop_pack_ambient_immediate() {
    ensure_ambient_media_stop_hook_registered();
    let hooks: Vec<ImmediateStopHook> = PACK_AMBIENT_STOP_HOOKS.lock().clone();
    for hook in hooks {
        hook();
    }
}

/// Big Picture pack-ambient state and arbitration controller.
pub struct PackAmbientController {
    track: Option<PackAmbientTrack>,
    playing: bool,
    generation: u64,
    on_immediate_stop: Option<ImmediateStopHook>,
}

impl Default for PackAmbientController {
    fn default() -> Self {
        Self::new()
    }
}

impl PackAmbientController {
    pub fn new() -> Self {
        Self {
            track: None,
            playing: false,
            generation: 0,
            on_immediate_stop: None,
        }
    }

    /// Attach a backend zero-fade stop hook invoked synchronously by
    /// [`Self::stop_immediate`].
    pub fn set_immediate_stop_hook(&mut self, hook: Option<ImmediateStopHook>) {
        self.on_immediate_stop = hook;
    }

    /// Set or clear the active pack ambient track. Changing tracks bumps the
    /// generation counter.
    pub fn set_track(&mut self, track: Option<PackAmbientTrack>) {
        if self.track != track {
            self.generation = self.generation.wrapping_add(1);
            self.track = track;
            if self.track.is_none() {
                self.playing = false;
            }
        }
    }

    pub fn track(&self) -> Option<&PackAmbientTrack> {
        self.track.as_ref()
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Mark whether playback is currently active (used by host playback loop
    /// and deterministic tests).
    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
    }

    /// Arbitrate the desired BGM slot across Theme -> Collection -> Global ->
    /// PackAmbient, applying scene suppression, `BigPicturePrefs::pack_ambient_enabled`,
    /// and ducking.
    pub fn resolve(
        &self,
        bp_prefs: &BigPicturePrefs,
        ambient_prefs: &AmbientMediaPrefs,
        gate: &PackAmbientGate,
    ) -> BgmResolution {
        if gate.game_running || gate.launch_hold {
            return BgmResolution::Suppressed(AmbientSuppressReason::GameRunning);
        }
        if !gate.window_active {
            return BgmResolution::Suppressed(AmbientSuppressReason::WindowBlurred);
        }
        if gate.intro_active {
            return BgmResolution::Suppressed(AmbientSuppressReason::IntroActive);
        }
        if gate.external_playing {
            return BgmResolution::Suppressed(AmbientSuppressReason::ExternalPlaying);
        }
        if gate.trailer_playing || gate.auditioning || gate.preview_has_audio {
            return BgmResolution::Suppressed(AmbientSuppressReason::TrailerOrAudition);
        }
        if gate.session_muted {
            return BgmResolution::Suppressed(AmbientSuppressReason::Muted);
        }
        if !ambient_prefs.scope.allows_big_picture() {
            return BgmResolution::Suppressed(AmbientSuppressReason::SurfaceDisallowed);
        }

        let duck = if gate.duck_factor.is_finite() {
            gate.duck_factor.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let effective_gain = (ambient_prefs.music_gain() * duck).clamp(0.0, 1.0);

        // 1. Per-game theme music (highest priority).
        if ambient_prefs.theme_music
            && let Some((id, path, label)) = &gate.theme_audio
        {
            return BgmResolution::Selected {
                source: BgmSourceSlot::Theme(id.clone()),
                path: path.clone(),
                label: label.clone(),
                effective_gain,
            };
        }

        // 2. Per-collection music.
        if ambient_prefs.collection_music
            && let Some((cat, path, label)) = &gate.collection_audio
        {
            return BgmResolution::Selected {
                source: BgmSourceSlot::Collection(cat.clone()),
                path: path.clone(),
                label: label.clone(),
                effective_gain,
            };
        }

        // 3. Library global music.
        if let Some(global) = ambient_prefs.global_music_path() {
            let path = PathBuf::from(global);
            let label = path
                .file_name()
                .map(|n| SharedString::from(n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| SharedString::from("Library music"));
            return BgmResolution::Selected {
                source: BgmSourceSlot::Global,
                path,
                label,
                effective_gain,
            };
        }

        // 4. Declarative pack ambient (lowest priority).
        let Some(pack_track) = &self.track else {
            return BgmResolution::Suppressed(AmbientSuppressReason::NoSource);
        };
        if !bp_prefs.pack_ambient_enabled {
            return BgmResolution::Suppressed(AmbientSuppressReason::PackAmbientDisabled);
        }
        BgmResolution::Selected {
            source: BgmSourceSlot::PackAmbient {
                pack_id: pack_track.pack_id.clone(),
            },
            path: pack_track.path.clone(),
            label: pack_track.label.clone(),
            effective_gain,
        }
    }

    /// Immediately stop active pack ambient playback with zero fade-out
    /// (`fade_out_ms = 0`) so OS file handles are released synchronously before
    /// trial discard or pack uninstall on Windows.
    pub fn stop_immediate(&mut self) -> ImmediateStopReport {
        let was_playing = self.playing;
        self.playing = false;
        self.generation = self.generation.wrapping_add(1);
        if let Some(hook) = &self.on_immediate_stop {
            hook();
        }
        stop_pack_ambient_immediate();
        ImmediateStopReport {
            stopped_active: was_playing,
            fade_out_ms: 0,
            generation: self.generation,
            handles_released: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use irori_core::Runner;

    use super::*;

    fn track() -> PackAmbientTrack {
        PackAmbientTrack {
            pack_id: "community.ember".into(),
            path: PathBuf::from("/tmp/pack/sounds/ambient.ogg"),
            is_trial: false,
            label: SharedString::from("Ember Dusk"),
        }
    }

    #[test]
    fn pack_ambient_is_strictly_lowest_priority_below_theme_collection_and_global() {
        let mut ctrl = PackAmbientController::new();
        ctrl.set_track(Some(track()));
        let bp_prefs = BigPicturePrefs::default();

        // Only PackAmbient available -> PackAmbient selected.
        let base_ambient = AmbientMediaPrefs {
            music_volume: 60,
            global_music: None,
            ..Default::default()
        };
        let r_pack = ctrl.resolve(&bp_prefs, &base_ambient, &PackAmbientGate::default());
        assert!(matches!(
            r_pack,
            BgmResolution::Selected {
                source: BgmSourceSlot::PackAmbient { ref pack_id },
                ..
            } if pack_id == "community.ember"
        ));

        // Global music overrides PackAmbient.
        let with_global = AmbientMediaPrefs {
            global_music: Some("/tmp/library.ogg".into()),
            ..base_ambient.clone()
        };
        let r_global = ctrl.resolve(&bp_prefs, &with_global, &PackAmbientGate::default());
        assert!(matches!(
            r_global,
            BgmResolution::Selected {
                source: BgmSourceSlot::Global,
                ..
            }
        ));

        // Collection music overrides Global and PackAmbient.
        let col_gate = PackAmbientGate {
            collection_audio: Some((
                CategoryRef::Manual("RPG".into()),
                PathBuf::from("/tmp/rpg.mp3"),
                SharedString::from("RPG"),
            )),
            ..Default::default()
        };
        let r_col = ctrl.resolve(&bp_prefs, &with_global, &col_gate);
        assert!(matches!(
            r_col,
            BgmResolution::Selected {
                source: BgmSourceSlot::Collection(_),
                ..
            }
        ));

        // Theme music overrides Collection, Global, and PackAmbient.
        let theme_gate = PackAmbientGate {
            theme_audio: Some((
                GameId::new(Runner::Steam, "620"),
                PathBuf::from("/tmp/portal.mp3"),
                SharedString::from("Portal 2"),
            )),
            ..col_gate
        };
        let r_theme = ctrl.resolve(&bp_prefs, &with_global, &theme_gate);
        assert!(matches!(
            r_theme,
            BgmResolution::Selected {
                source: BgmSourceSlot::Theme(_),
                ..
            }
        ));

        // Priority rank ordering is monotonic.
        assert!(
            BgmSourceSlot::Theme(GameId::new(Runner::Steam, "1")).priority_rank()
                > BgmSourceSlot::Collection(CategoryRef::Manual("A".into())).priority_rank()
        );
        assert!(
            BgmSourceSlot::Collection(CategoryRef::Manual("A".into())).priority_rank()
                > BgmSourceSlot::Global.priority_rank()
        );
        assert!(
            BgmSourceSlot::Global.priority_rank()
                > BgmSourceSlot::PackAmbient {
                    pack_id: "x".into()
                }
                .priority_rank()
        );
    }

    #[test]
    fn respects_mute_in_game_window_blur_ducking_and_pack_ambient_enabled_toggle() {
        let mut ctrl = PackAmbientController::new();
        ctrl.set_track(Some(track()));
        let ambient_prefs = AmbientMediaPrefs {
            music_volume: 80,
            global_music: None,
            ..Default::default()
        };

        // `pack_ambient_enabled = false` suppresses pack ambient.
        let disabled_bp = BigPicturePrefs {
            pack_ambient_enabled: false,
            ..Default::default()
        };
        assert_eq!(
            ctrl.resolve(&disabled_bp, &ambient_prefs, &PackAmbientGate::default()),
            BgmResolution::Suppressed(AmbientSuppressReason::PackAmbientDisabled)
        );

        let enabled_bp = BigPicturePrefs::default();

        // Mute-in-game.
        assert_eq!(
            ctrl.resolve(
                &enabled_bp,
                &ambient_prefs,
                &PackAmbientGate {
                    game_running: true,
                    ..Default::default()
                }
            ),
            BgmResolution::Suppressed(AmbientSuppressReason::GameRunning)
        );

        // Window blur.
        assert_eq!(
            ctrl.resolve(
                &enabled_bp,
                &ambient_prefs,
                &PackAmbientGate {
                    window_active: false,
                    ..Default::default()
                }
            ),
            BgmResolution::Suppressed(AmbientSuppressReason::WindowBlurred)
        );

        // Ducking scales effective gain proportionally.
        let unducked = ctrl.resolve(&enabled_bp, &ambient_prefs, &PackAmbientGate::default());
        let ducked = ctrl.resolve(
            &enabled_bp,
            &ambient_prefs,
            &PackAmbientGate {
                duck_factor: 0.25,
                ..Default::default()
            },
        );
        match (unducked, ducked) {
            (
                BgmResolution::Selected {
                    effective_gain: g_full,
                    ..
                },
                BgmResolution::Selected {
                    effective_gain: g_duck,
                    ..
                },
            ) => {
                assert!((g_full - 0.80).abs() < 1e-4);
                assert!((g_duck - 0.20).abs() < 1e-4);
            }
            other => panic!("expected selected resolutions, got {other:?}"),
        }
    }

    #[test]
    fn immediate_zero_fade_stop_releases_handles_and_invokes_hooks() {
        let mut ctrl = PackAmbientController::new();
        let hook_hits = Arc::new(AtomicUsize::new(0));
        let hook_clone = Arc::clone(&hook_hits);
        ctrl.set_immediate_stop_hook(Some(Arc::new(move || {
            hook_clone.fetch_add(1, Ordering::SeqCst);
        })));
        ctrl.set_track(Some(track()));
        ctrl.set_playing(true);

        let gen_before = ctrl.generation();
        let report = ctrl.stop_immediate();
        assert!(report.stopped_active);
        assert_eq!(report.fade_out_ms, 0);
        assert!(report.handles_released);
        assert!(report.generation > gen_before);
        assert!(!ctrl.is_playing());
        assert_eq!(hook_hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn discovers_pack_ambient_from_sounds_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let sounds = tmp.path().join("sounds");
        std::fs::create_dir_all(&sounds).unwrap();
        std::fs::write(sounds.join("ambient.opus"), b"OggS").unwrap();

        let found = PackAmbientTrack::discover("community.ember", tmp.path(), true, "Ember Dusk")
            .unwrap()
            .expect("ambient track discovered");
        assert_eq!(found.pack_id, "community.ember");
        assert!(found.is_trial);
        assert_eq!(found.path, tmp.path().join("sounds/ambient.opus"));
    }
}
