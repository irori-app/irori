//! Strongly-typed `serde` settings, HUD, controller, Big Picture, prefix
//! profile, and launch-extra schemas for Irori. Pure data models with zero
//! `unsafe` code and zero network or subprocess I/O.

#![forbid(unsafe_code)]

use std::sync::Arc;

pub mod big_picture_prefs;
pub mod controller_prefs;
pub mod hud;
pub mod launch_extras;
pub mod merged_lists;
pub mod prefix_profiles;
pub mod settings;
pub mod steam_sync;
pub mod user_actions;

pub use hud::{
    CustomPresetSnapshot, FpsLimitMethod, GameHudMode, GameHudSettings, GlobalHudMode,
    GlobalHudSettings, GpuSelection, HardwareVendor, HudBackend, HudColorPalette, HudOrientation,
    HudPosition, HudPreset, HudVsync, MangoHudProfile, MetalHudAlignment, MetalHudSettings,
    ModifierSide, ResolvedHud, RtssFramePacing, RtssLimiterOptions, RtssLocalState, RtssSettings,
    ThemeHudColors,
};
pub use irori_core::{NetworkMode, WineKind};
pub use launch_extras::{LaunchPreset, LaunchProgram};
pub use prefix_profiles::{
    CustomPrefixProfile, GAMING_PROFILE_VERBS, PREFIX_PROFILE_MARKER_FILE, PREFIX_VERB_GROUPS,
    PROFILE_GAMING_ID, PROFILE_NONE_ID, PrefixProfileMarker, PrefixVerbGroup,
    ResolvedPrefixProfile, VerbValidationError,
};
pub use settings::*;
pub use user_actions::UserAction;

/// Typed operation context carrying effective [`GameSettings`].
pub type OpContext = irori_core::store::OpContext<GameSettings>;

/// Typed first-launch preparation request carrying effective [`GameSettings`].
pub type PrepareRequest = irori_core::launch::PrepareRequest<GameSettings>;

/// Typed game launch request carrying effective [`GameSettings`].
pub type LaunchRequest = irori_core::launch::LaunchRequest<GameSettings>;

/// Dynamically dispatched store adapter typed with [`GameSettings`].
pub type DynStore = Arc<dyn irori_core::store::Store<GameSettings>>;

/// Read access to current application settings, handed to stores at
/// construction (worker counts, speed limits, install paths).
pub type SettingsFn = Arc<dyn Fn() -> Arc<AppSettings> + Send + Sync>;

impl irori_core::paths::ProtectedDirs for AppSettings {
    fn protected_root_paths(&self) -> [&str; 4] {
        [
            &self.default_install_path,
            &self.default_wine_prefix_dir,
            &self.compat_tools_path,
            &self.web_downloads.default_folder,
        ]
    }

    fn install_folder_for(&self, runner: &irori_core::Runner) -> String {
        self.install_folder(runner)
    }
}
