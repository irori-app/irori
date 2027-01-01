//! Narrow Steam capability port (launch options, client library reader,
//! friends, Aurelia CLI session/QR login, macOS bottles, and sign-in helpers).

use std::collections::HashSet;
use std::fmt;
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use irori_core::process::CancellationToken;
use irori_core::{
    AppSettings, MacSteamBottleConfig, MacSteamBottleKind, OpContext, WineInstallation,
};
use irori_runtime::aurelia::LocatedAurelia;
use tokio::sync::mpsc;

pub const STEAM_LOGIN_URL: &str = "https://store.steampowered.com/login/";
pub const STEAM_API_KEY_URL: &str = "https://steamcommunity.com/dev/apikey";
pub const STEAM_PRIVACY_URL: &str = "https://steamcommunity.com/my/edit/settings";
const MIN_STEAMID64: u64 = 76_561_197_960_265_728;
pub const FRIENDS_MAX_AGE: Duration = Duration::from_secs(60);

pub fn parse_steamid_input(raw: &str) -> Result<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Enter your 17-digit SteamID64.");
    }
    let candidate = trimmed
        .strip_prefix("https://steamcommunity.com/profiles/")
        .or_else(|| trimmed.strip_prefix("http://steamcommunity.com/profiles/"))
        .or_else(|| trimmed.strip_prefix("steamcommunity.com/profiles/"))
        .map_or(trimmed, |rest| {
            rest.split(['/', '?', '#']).next().unwrap_or("")
        });
    let Ok(id) = candidate.parse::<u64>() else {
        bail!("Enter a 17-digit SteamID64 (or a steamcommunity.com/profiles/... link).");
    };
    if id < MIN_STEAMID64 {
        bail!("That doesn't look like a valid SteamID64.");
    }
    Ok(id)
}

pub fn validate_api_key(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.len() != 32 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("Steam Web API keys are 32 hexadecimal characters (0-9, A-F).");
    }
    Ok(trimmed.to_string())
}

/// Infer a human-readable Wine build name from a macOS `bin/wine` path.
pub fn runtime_display_name(bin: &Path) -> Option<String> {
    const SKIP: &[&str] = &[
        "bin",
        "wine",
        "resources",
        "contents",
        "sharedsupport",
        "crossover",
        "wswine.bundle",
        "usr",
        "local",
        "opt",
        "homebrew",
        "applications",
        "tools",
    ];
    for ancestor in bin.parent()?.ancestors().take(6) {
        let name = ancestor.file_name()?.to_string_lossy();
        let trimmed = name.strip_suffix(".app").unwrap_or(&name);
        if !trimmed.is_empty() && !SKIP.contains(&trimmed.to_ascii_lowercase().as_str()) {
            return Some(trimmed.to_string());
        }
    }
    None
}

/// Steam Guide/Home button focus and global in-game overlay state across all
/// local Steam accounts (`userdata/*/config/localconfig.vdf`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamGuideOverlayState {
    pub available: bool,
    pub accounts: usize,
    pub disabled: bool,
    pub steam_running: bool,
    pub can_close_steam: bool,
}

/// Launch options snapshot read from Steam's `localconfig.vdf`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchOptionsState {
    pub line: Option<String>,
    pub steam_running: bool,
    pub can_close_steam: bool,
}

/// Returned in the error chain when Steam is running and would overwrite edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SteamRunning;

impl fmt::Display for SteamRunning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Steam is running. Close Steam to change its settings for the game.")
    }
}

impl std::error::Error for SteamRunning {}

/// Mode for reading the Steam library from the running Steam client.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ClientLibraryMode {
    #[default]
    Off,
    Once,
    Keep,
}

/// Why the Steam client library could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientLibraryError {
    NotRunning,
    DebuggingOff { millennium: bool },
    NotSteam { port: u16 },
    Starting,
    Unsupported,
    SteamSession,
}

impl fmt::Display for ClientLibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRunning => f.write_str("Steam isn't running."),
            Self::DebuggingOff { millennium: false } => {
                f.write_str("Steam runs without remote debugging. Restart Steam to turn it on.")
            }
            Self::DebuggingOff { millennium: true } => f.write_str(
                "Steam runs without a debugging port Irori can find. Millennium manages Steam's debugging port; check its settings.",
            ),
            Self::NotSteam { port } => write!(
                f,
                "Another program uses port {port}, the one Steam's debugging needs."
            ),
            Self::Starting => {
                f.write_str("Steam hasn't loaded your library yet. Sign in to Steam and try again.")
            }
            Self::Unsupported => {
                f.write_str("This version of Steam keeps its library where Irori can't read it.")
            }
            Self::SteamSession => f.write_str("Steam runs this session, so Irori can't restart it."),
        }
    }
}

impl std::error::Error for ClientLibraryError {}

/// Status of Steam client library reading shown in Stores Hub and Onboarding.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClientLibraryState {
    pub mode: ClientLibraryMode,
    pub marker: bool,
    pub own_marker: bool,
    pub games: usize,
    pub read_at: Option<u64>,
    pub hint_dismissed: bool,
    pub can_restart_steam: bool,
    pub signed_in: bool,
    pub steam_found: bool,
}

impl ClientLibraryState {
    pub fn suggest(&self) -> bool {
        self.steam_found
            && !self.signed_in
            && self.read_at.is_none()
            && self.mode == ClientLibraryMode::Off
            && !self.hint_dismissed
            && self.can_restart_steam
    }
}

/// Summary of games hidden in Steam.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SteamHiddenGames {
    pub known: bool,
    pub count: usize,
    pub signed_in: bool,
    pub steam_found: bool,
}

/// Preview entry for one manual Steam collection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamCollectionPreview {
    pub name: String,
    pub game_count: usize,
}

/// Summary of Steam's favourites and manual collections cached in memory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SteamCollectionsInfo {
    pub known: bool,
    pub favourites: usize,
    pub collections: usize,
    pub collection_items: Vec<SteamCollectionPreview>,
    pub signed_in: bool,
    pub steam_found: bool,
}

/// Online status of a Steam friend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FriendState {
    Online,
    Busy,
    Away,
    Offline,
}

/// A safe `steam://` link built from numeric identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FriendLink {
    FriendsList,
    Message(u64),
    JoinLobby { app: u32, lobby: u64, friend: u64 },
    Connect(SocketAddrV4),
}

impl FriendLink {
    pub fn url(self) -> String {
        match self {
            Self::FriendsList => "steam://open/friends".into(),
            Self::Message(friend) => format!("steam://friends/message/{friend}"),
            Self::JoinLobby { app, lobby, friend } => {
                format!("steam://joinlobby/{app}/{lobby}/{friend}")
            }
            Self::Connect(addr) => format!("steam://connect/{addr}"),
        }
    }
}

/// One Steam friend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamFriend {
    pub steamid: u64,
    pub name: String,
    pub avatar: String,
    pub profile: String,
    pub state: FriendState,
    pub playing: Option<(u32, String)>,
    pub join: Option<FriendLink>,
}

/// Cached Steam friends list.
#[derive(Debug, Clone, Default)]
pub struct Friends {
    pub list: Vec<SteamFriend>,
    pub read_at: Option<Instant>,
}

impl Friends {
    pub fn is_fresh(&self) -> bool {
        self.read_at.is_some_and(|t| t.elapsed() < FRIENDS_MAX_AGE)
    }

    pub fn playing(&self, app: u32) -> impl Iterator<Item = &SteamFriend> {
        self.list
            .iter()
            .filter(move |f| matches!(f.playing, Some((a, _)) if a == app && a != 0))
    }
}

/// One complete, private stdin frame. The bridge checks this again before writing.
pub const STEAM_CHAT_MAX_BYTES: usize = 2_000;

pub fn valid_chat_message(text: &str) -> bool {
    text.len() <= STEAM_CHAT_MAX_BYTES
        && !text.trim().is_empty()
        && !text.chars().any(char::is_control)
}

/// Messages only live in memory. Do not derive Debug or put bodies in the event bus.
#[derive(Clone, PartialEq, Eq)]
pub struct SteamChatMessage {
    pub from_self: bool,
    pub text: String,
    pub timestamp: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SocialAction {
    Add(u64),
    Remove(u64),
    Presence(bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct UnreadSession {
    pub friend: u64,
    pub timestamp: u32,
    pub count: u32,
}

pub enum SteamChatEvent {
    Typing,
    GameInvite,
    Message(SteamChatMessage),
    /// Replace the view with the reconciled, chronological history after a send.
    History(Vec<SteamChatMessage>),
    /// No reliable evidence of delivery. Never retry automatically.
    Unconfirmed,
}

/// Keep at most one send outstanding, until History or Unconfirmed.
/// Cancel on navigation. An ended event stream also means the chat is closed.
pub struct SteamChat {
    pub messages: Vec<SteamChatMessage>,
    pub outgoing: mpsc::Sender<String>,
    pub events: mpsc::Receiver<SteamChatEvent>,
}

/// Session state of the optional Aurelia CLI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AureliaSessionState {
    #[default]
    Unknown,
    LoggedOut,
    LoggedIn {
        account: Option<String>,
        steam_id: Option<u64>,
    },
    Offline,
}

impl AureliaSessionState {
    pub fn is_logged_in(&self) -> bool {
        matches!(self, Self::LoggedIn { .. })
    }
}

/// Intermediate event emitted during Aurelia QR login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AureliaQrEvent {
    Challenge(String),
    Scanned,
}

/// Approved login result returned by Aurelia QR login.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AureliaQrLoginResult {
    pub account: Option<String>,
    pub steam_id: Option<u64>,
}

/// Auto-detected macOS Windows Steam bottle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedBottle {
    pub kind: MacSteamBottleKind,
    pub name: String,
    pub prefix_path: PathBuf,
    pub steam_dir: PathBuf,
    pub steam_exe: PathBuf,
    pub wine_bin: Option<PathBuf>,
    pub installed_games: usize,
}

impl DetectedBottle {
    pub fn to_config(&self) -> MacSteamBottleConfig {
        MacSteamBottleConfig {
            kind: self.kind,
            bottle_name: Some(self.name.clone()),
            prefix_path: self.prefix_path.clone(),
            wine_bin: self.wine_bin.clone(),
            enabled: true,
        }
    }
}

/// Capability trait exposing Steam operations to feature UI crates without
/// depending on `irori-steam`.
#[derive(Debug, Clone, Default)]
pub struct CompatTools {
    pub installed: Vec<(String, String)>,
    pub current: Option<String>,
    pub running: bool,
    pub can_close: bool,
}

#[irori_core::async_trait]
pub trait SteamPort: Send + Sync {
    async fn compat_tools(&self, _app: &str) -> Result<CompatTools> {
        bail!("Steam compatibility tools unavailable")
    }
    async fn set_compat_tool(&self, _app: &str, _tool: Option<&str>) -> Result<()> {
        bail!("Steam compatibility tools unavailable")
    }
    async fn launch_options(&self, app_name: &str) -> Result<LaunchOptionsState>;
    async fn set_launch_options(&self, app_name: &str, line: Option<String>) -> Result<()>;
    async fn guide_overlay_state(&self) -> Result<SteamGuideOverlayState> {
        Ok(SteamGuideOverlayState::default())
    }
    async fn set_guide_overlay_disabled(&self, _disabled: bool) -> Result<usize> {
        bail!("Steam Guide and overlay settings unavailable")
    }
    async fn close_steam(&self) -> Result<()>;

    fn has_account(&self) -> bool;
    /// Principal SteamID64 and account generation, including sign-out and back in.
    fn friends_identity(&self) -> Option<(u64, u64)> {
        None
    }
    async fn friends(&self, force: bool) -> Result<Option<Friends>>;
    async fn open_friend_link(&self, link: FriendLink) -> Result<()>;
    async fn unread_sessions(&self, _identity: (u64, u64)) -> Result<Vec<UnreadSession>> {
        bail!("Steam chat unavailable")
    }
    async fn social_action(&self, _identity: (u64, u64), _action: SocialAction) -> Result<()> {
        bail!("Aurelia unavailable")
    }

    /// Local opt-in and availability only. Opening verifies the live session.
    fn chat_available(&self) -> bool {
        false
    }
    async fn open_chat(
        &self,
        _identity: (u64, u64),
        _friend: u64,
        _cancel: CancellationToken,
    ) -> Result<SteamChat> {
        bail!("Steam chat unavailable")
    }

    fn client_library_state(&self) -> ClientLibraryState;
    fn hidden_games(&self) -> SteamHiddenGames;
    fn collections_info(&self) -> SteamCollectionsInfo;
    async fn dismiss_client_library_hint(&self) -> Result<()>;
    async fn enable_client_library(&self, mode: ClientLibraryMode) -> Result<()>;
    async fn read_client_library(&self, restart: bool) -> Result<usize>;
    async fn disable_client_library(&self) -> Result<()>;
    async fn forget_client_library(&self) -> Result<()>;

    fn steam_dir_path(&self) -> PathBuf;
    fn steam_library_folders(&self) -> Vec<PathBuf>;
    fn local_remembered_steamids(&self) -> HashSet<String>;
    fn detected_local_steamid(&self, settings: &AppSettings) -> Option<String>;
    fn web_login_input(&self, webview_payload_json: &str) -> Result<String>;
    fn api_key_login_input(&self, steamid: u64, api_key: &str) -> String;

    fn aurelia_session(&self) -> AureliaSessionState;
    fn set_aurelia_session(&self, state: AureliaSessionState);
    fn set_located_aurelia(&self, located: Option<LocatedAurelia>);
    fn mark_aurelia_logged_out(&self);
    async fn refresh_aurelia_binary(&self) -> Option<LocatedAurelia>;
    async fn refresh_aurelia_session(&self) -> AureliaSessionState;
    fn has_aurelia_client(&self) -> bool;
    async fn aurelia_logout(&self, fallback: Option<LocatedAurelia>) -> Result<()>;
    async fn aurelia_login_qr(
        &self,
        fallback: Option<LocatedAurelia>,
        on_event: Box<dyn Fn(AureliaQrEvent) + Send + Sync>,
        cancel: CancellationToken,
    ) -> Result<AureliaQrLoginResult>;

    async fn detect_mac_bottles(&self) -> Vec<DetectedBottle>;
    async fn list_mac_bottle_runtimes(&self) -> Vec<WineInstallation>;
    async fn create_managed_mac_bottle_with(
        &self,
        custom_wine: Option<WineInstallation>,
        prefix_name: Option<String>,
        ctx: &OpContext,
    ) -> Result<MacSteamBottleConfig>;
    async fn open_mac_bottle_steam(&self) -> Result<()>;
    async fn kill_mac_bottle(&self) -> Result<()>;
}
