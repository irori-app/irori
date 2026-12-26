//! Irori core: the domain model and contracts shared by every other crate.
//! No UI dependency; everything here is usable from tests and headless tools.

pub mod achievement_cache;
pub mod achievement_sets;
pub mod age_rating;
pub mod archive_guard;
pub mod big_picture_prefs;
pub mod controller_prefs;
pub mod controller_support;
pub mod crash;
pub mod dll_override;
pub mod events;
pub mod exe_detect;
pub mod flatpak;
pub mod fs_guard;
pub mod fs_part;
pub mod fs_watch;
pub mod game;
pub mod game_mode;
pub mod github_releases;
pub mod home_rename;
pub mod host;
pub mod http;
pub mod hud;
pub mod install;
pub mod json_store;
pub mod launch;
pub mod launch_extras;
pub mod log_cap;
pub mod merged_lists;
pub mod net;
pub mod overlay_support;
pub mod paths;
pub mod platform;
pub use platform::HostPlatform;
pub mod prefix_profiles;
pub mod process;
pub mod program_kind;
pub mod relocation;
pub mod review_scores;
pub mod runner;
pub mod session_config;
pub mod settings;
pub mod status;
pub mod store;
pub mod store_helpers;
pub mod task;
pub mod text;
pub mod user_actions;
pub mod util;

pub use age_rating::{AgeRating, RatingSystem};
pub use controller_support::ControllerSupport;
pub use dll_override::{DllMode, DllOverride};
pub use events::{Event, EventBus, Notice, NoticeLevel};
pub use exe_detect::{
    DetectDecision, DetectOptions, DetectResult, ExecutableCandidate, ExecutableSignal,
    ExecutableSource,
};
pub use game::*;
pub use game_mode::GameMode;
pub use hud::{
    CustomPresetSnapshot, FpsLimitMethod, GameHudMode, GameHudSettings, GlobalHudMode,
    GlobalHudSettings, GpuSelection, HardwareVendor, HudBackend, HudColorPalette, HudOrientation,
    HudPosition, HudPreset, HudVsync, MangoHudProfile, MetalHudAlignment, MetalHudSettings,
    ModifierSide, ResolvedHud, RtssDetectionLevel, RtssFramePacing, RtssLimiterOptions,
    RtssLocalState, RtssSessionMarker, RtssSettings, RtssSource, ThemeHudColors,
};
pub use install::*;
pub use launch::*;
pub use launch_extras::{LaunchPreset, LaunchProgram};
pub use paths::Paths;
pub use prefix_profiles::{
    CustomPrefixProfile, GAMING_PROFILE_VERBS, PREFIX_PROFILE_MARKER_FILE, PREFIX_VERB_GROUPS,
    PROFILE_GAMING_ID, PROFILE_NONE_ID, PrefixProfileMarker, PrefixVerbGroup,
    ResolvedPrefixProfile, VerbValidationError,
};
pub use review_scores::ReviewScores;
pub use runner::{GameId, GameKey, InstallPlatform, Runner};
pub use settings::*;
pub use status::{GameStatus, StatusKind};
pub use store::{
    AchievementSignal, AureliaAuthRequired, AureliaUnavailable, ClientAction, DynStore,
    InstallInfoQuery, LoginApproval, LoginFlow, MAIN_ACCOUNT, OpContext, SessionExpired,
    SettingsFn, Store, StoreAccount, StoreCapabilities, StoreDescriptor, StoreIconHint,
};
pub use user_actions::UserAction;

pub use anyhow;
pub use async_trait::async_trait;
