//! Optional external Aurelia backend for Steam installs, updates, cloud saves,
//! non-VAC game launches, and Steam Workshop management.
//!
//! Strictly opt-in (`iroriSteamUseAurelia`, default `false`). Never bundled
//! with Irori and runs zero network requests or subprocesses while disabled.

mod chat;
pub mod client;
pub mod download;
pub mod launch;
pub(crate) mod libraries;
pub mod ops;
mod parse;
pub mod types;
pub mod workshop;

#[cfg(test)]
mod tests;

pub use chat::{Chat, ChatEvent, ChatMessage, SocialAction};
pub use client::{
    AureliaCapabilities, AureliaClient, AureliaCloudSyncResult, AureliaGame, AureliaGameInfo,
    AureliaInstallEstimate, AureliaLaunchTarget, AureliaLoginHealth, AureliaQrEvent,
    AureliaQrLoginResult, AureliaWorkshopBrowsePage, AureliaWorkshopItem,
    AureliaWorkshopStatusItem,
};
pub use download::{AureliaSource, LocatedAurelia};
pub use launch::{
    AureliaLaunchHost, BuiltAureliaLaunchOptions, ResolvedLaunchTarget,
    build_aurelia_launch_options, resolve_launch_target,
};
pub use ops::{AureliaLaunchGuard, AureliaSessionState, VacFallbackReason};
