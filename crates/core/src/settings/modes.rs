//! Per-game launch mode enums shared across stores, services, and settings UI.

use serde::{Deserialize, Serialize};

/// How Irori launches a GOG game on Windows (`iroriGogLaunchMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GogLaunchMode {
    /// Follow the global GOG setting (`gog_launch_via_galaxy`) when GOG Galaxy
    /// owns the install; otherwise launch directly.
    #[default]
    Auto,
    /// Always launch the game's executable directly with Irori's built-in
    /// Galaxy service.
    Direct,
    /// Hand the launch over to `GalaxyClient.exe` when GOG Galaxy is installed.
    Galaxy,
}

/// Steam integration mode used when Irori launches a Steam game through the
/// optional external Aurelia backend (`iroriAureliaSteamMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AureliaSteamMode {
    /// Follow Aurelia's recommended default launch target.
    #[default]
    Auto,
    /// Bridge to the host Steam client (`--steam-mode host` for Windows builds,
    /// `--steam` for native builds).
    Host,
    /// Run standalone without a Steam client (`--steam-mode none` for Windows
    /// builds, plain launch for native builds).
    None,
    /// Run through Aurelia's in-Wine Steam client (`--steam-mode wine`).
    Wine,
}

/// How Irori tracks a sideloaded game's running session (`iroriSessionTrackMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionTrackMode {
    /// Wait directly on the launched process.
    #[default]
    Auto,
    /// Follow processes whose command line contains `iroriSessionTrackProcess`.
    Process,
    /// Follow processes running from `iroriSessionTrackFolder`.
    Folder,
}

impl SessionTrackMode {
    /// Stable serialized key (`"auto"`, `"process"`, `"folder"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Process => "process",
            Self::Folder => "folder",
        }
    }
}
