//! Irori core: pure domain model, identifiers, paths, events, and store contracts
//! shared across the workspace. Settings schemas live in `irori-settings-schema`
//! and mutable I/O/OS utilities live in `irori-core-io`.

pub mod achievement_sets;
pub mod age_rating;
pub mod cmd_spec;
pub mod controller_support;
pub mod dll_override;
pub mod events;
pub mod executable;
pub mod game;
pub mod game_mode;
pub mod install;
pub mod launch;
pub mod net_mode;
pub mod overlay_support;
pub mod paths;
pub mod platform;
pub use platform::HostPlatform;
pub mod program_kind;
pub mod review_scores;
pub mod runner;
pub mod status;
pub mod store;
pub mod task;
pub mod text;
pub mod util;

pub use age_rating::{AgeRating, RatingSystem};
pub use cmd_spec::{CancellationToken, CommandSpec, ConsoleWindow};
pub use controller_support::ControllerSupport;
pub use dll_override::{DllMode, DllOverride};
pub use events::{Event, EventBus, Notice, NoticeLevel};
pub use executable::{
    DetectDecision, DetectOptions, DetectResult, ExecutableCandidate, ExecutableSignal,
    ExecutableSource,
};
pub use game::*;
pub use game_mode::GameMode;
pub use install::*;
pub use launch::*;
pub use net_mode::NetworkMode;
pub use paths::{Paths, ProtectedDirs};
pub use review_scores::ReviewScores;
pub use runner::{GameId, GameKey, InstallPlatform, Runner};
pub use status::{GameStatus, StatusKind};
pub use store::{
    AchievementSignal, AureliaAuthRequired, AureliaUnavailable, ClientAction, InstallInfoQuery,
    LoginApproval, LoginFlow, MAIN_ACCOUNT, OpContext, SessionExpired, Store, StoreAccount,
    StoreCapabilities, StoreDescriptor, StoreIconHint,
};

pub use anyhow;
pub use async_trait::async_trait;
