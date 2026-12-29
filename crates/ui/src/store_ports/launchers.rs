//! Narrow third-party Windows launchers and Xbox Live capability port.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Result;
use irori_core::{EnvVar, OpContext, WineInstallation};
use serde::{Deserialize, Serialize};

/// Display name for the Windows Xbox app.
pub const XBOX_APP: &str = "Xbox app";

/// How long cached Xbox friends remain fresh before re-fetching.
const FRIENDS_MAX_AGE: Duration = Duration::from_secs(60);

/// A third-party launcher whose installed games Irori can list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LauncherKind {
    #[serde(rename = "battlenet")]
    BattleNet,
    #[serde(rename = "ea")]
    EaApp,
    #[serde(rename = "ubisoft")]
    Ubisoft,
    #[serde(rename = "rockstar")]
    Rockstar,
    #[serde(rename = "taptap")]
    TapTap,
}

impl LauncherKind {
    /// Every launcher, in the order Irori shows them.
    pub const ALL: [LauncherKind; 5] = [
        LauncherKind::BattleNet,
        LauncherKind::EaApp,
        LauncherKind::Ubisoft,
        LauncherKind::Rockstar,
        LauncherKind::TapTap,
    ];

    /// Stable id; Irori's app names for this launcher's games are `<id>:<game id>`.
    pub fn id(self) -> &'static str {
        match self {
            LauncherKind::BattleNet => "battlenet",
            LauncherKind::EaApp => "ea",
            LauncherKind::Ubisoft => "ubisoft",
            LauncherKind::Rockstar => "rockstar",
            LauncherKind::TapTap => "taptap",
        }
    }

    /// The launcher for an [`id`](Self::id).
    pub fn from_id(id: &str) -> Option<LauncherKind> {
        LauncherKind::ALL.into_iter().find(|l| l.id() == id)
    }

    /// The launcher's own name, never translated.
    pub fn display_name(self) -> &'static str {
        match self {
            LauncherKind::BattleNet => "Battle.net",
            LauncherKind::EaApp => "EA app",
            LauncherKind::Ubisoft => "Ubisoft Connect",
            LauncherKind::Rockstar => "Rockstar Games Launcher",
            LauncherKind::TapTap => "TapTap",
        }
    }
}

/// Whether someone is signed in to a launcher, as far as its local data tells.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum LauncherSignIn {
    SignedIn,
    SignedOut,
    #[default]
    Unknown,
}

/// Persisted setup state for one third-party launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherSetup {
    pub prefix: PathBuf,
    pub wine: WineInstallation,
    pub set_up_at: String,
    pub settings: serde_json::Map<String, serde_json::Value>,
}

/// Status of one third-party launcher shown in Stores Hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherStatus {
    pub launcher: LauncherKind,
    pub setup: Option<LauncherSetup>,
    pub installed: bool,
    pub games: usize,
    pub sign_in: LauncherSignIn,
}

/// Status of the Windows Xbox app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XboxStatus {
    pub supported: bool,
    pub app_installed: bool,
    pub games: usize,
}

/// Status of the optional Xbox Live account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XboxAccountStatus {
    pub available: bool,
    pub gamertag: Option<String>,
    pub expired: Option<String>,
    pub titles: usize,
}

/// Online presence state of an Xbox Live friend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum XboxOnlineState {
    Online,
    Away,
    Offline,
    #[default]
    Unknown,
}

/// One Xbox Live friend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XboxFriend {
    pub xuid: String,
    pub gamertag: String,
    pub picture: String,
    pub state: XboxOnlineState,
    pub playing: Option<String>,
    pub follows_back: bool,
    pub favorite: bool,
}

/// Cached Xbox Live friends list.
#[derive(Debug, Clone, Default)]
pub struct XboxFriends {
    pub list: Vec<XboxFriend>,
    pub read_at: Option<Instant>,
}

impl XboxFriends {
    pub fn is_fresh(&self) -> bool {
        self.read_at.is_some_and(|t| t.elapsed() < FRIENDS_MAX_AGE)
    }
}

/// Capability trait exposing third-party launcher management and Xbox Live
/// presence to feature UI crates without depending on `irori-launchers`.
#[irori_core::async_trait]
pub trait LaunchersPort: Send + Sync {
    fn default_prefix(&self, launcher: LauncherKind) -> PathBuf;
    fn statuses(&self) -> Vec<LauncherStatus>;
    fn xbox_status(&self) -> XboxStatus;
    fn xbox_account_status(&self) -> XboxAccountStatus;
    fn has_xbox_account(&self) -> bool;
    /// XUID and sign-in generation. Memory only, also safe while rendering.
    fn xbox_friends_identity(&self) -> Option<(String, u64)>;
    async fn xbox_friends(&self, force: bool) -> Result<Option<XboxFriends>>;
    async fn open_xbox_app(&self) -> Result<()>;
    fn wine_launchers(&self) -> Vec<LauncherKind>;
    fn known_launchers(&self) -> Vec<LauncherKind>;
    fn program(&self, launcher: LauncherKind) -> Option<PathBuf>;
    async fn set_up(
        &self,
        launcher: LauncherKind,
        wine: Option<WineInstallation>,
        prefix: Option<PathBuf>,
        ctx: &OpContext,
    ) -> Result<()>;
    async fn open(&self, launcher: LauncherKind) -> Result<()>;
    async fn adopt(
        &self,
        launcher: LauncherKind,
        prefix: PathBuf,
        wine: Option<WineInstallation>,
    ) -> Result<()>;
    async fn close(&self, launcher: LauncherKind) -> Result<()>;
    fn wine_settings(&self, launcher: LauncherKind) -> Option<(WineInstallation, Vec<EnvVar>)>;
    async fn set_wine_settings(
        &self,
        launcher: LauncherKind,
        wine: WineInstallation,
        variables: Vec<EnvVar>,
    ) -> Result<()>;
    async fn forget(&self, launcher: LauncherKind) -> Result<()>;
    async fn refresh(&self, full: bool) -> Result<()>;
    async fn logout(&self) -> Result<()>;
}
