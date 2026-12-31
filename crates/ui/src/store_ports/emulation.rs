//! Narrow emulation capability port (ROM scanning, LaunchBox art/metadata,
//! RomM server sync, ScummVM imports, and RetroAchievements emulator sign-in).

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::Result;
use irori_core::GameId;
use irori_engines::cheevos;
pub use irori_extras::launchbox::LaunchBoxGame;
use serde::{Deserialize, Serialize};

/// Account slot identifier for RetroAchievements inside `EmulationStore`.
pub const RETRO_SLOT: &str = "retroachievements";

/// Status of the local LaunchBox metadata database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchBoxStatus {
    Ready,
    Downloading,
    Missing,
}

/// Summary of one scanned ROM folder (or subfolder) for ROM Setup diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderScanSummary {
    pub path: PathBuf,
    pub root: PathBuf,
    pub resolved_system: Option<String>,
    pub overridden: bool,
    pub games: usize,
    pub unrecognized_no_folder_system: usize,
    pub unrecognized_ambiguous: usize,
}

impl FolderScanSummary {
    pub fn unrecognized(&self) -> usize {
        self.unrecognized_no_folder_system + self.unrecognized_ambiguous
    }
}

/// Preview entry for one ROM discovered when scanning a dropped or picked folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomEntry {
    pub app_name: String,
    pub system: String,
    pub title: String,
    pub tags: Vec<String>,
    pub path: PathBuf,
    pub discs: Vec<PathBuf>,
    pub size: u64,
    pub stem: String,
    pub root: PathBuf,
}

/// ScummVM metadata attached to an imported ScummVM target.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScummvmMeta {
    pub target: String,
    #[serde(default)]
    pub from_config: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_path: Option<PathBuf>,
}

/// Input item for upserting ScummVM targets into the emulation library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScummvmUpsertItem {
    pub title: String,
    pub tags: Vec<String>,
    pub stem: String,
    pub path: PathBuf,
    pub meta: ScummvmMeta,
}

/// Summary returned by upserting ScummVM entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScummvmUpsertReport {
    pub imported: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub ids: Vec<GameId>,
}

/// Credentials and TLS pinning input for connecting a RomM server.
#[derive(Clone, Default)]
pub struct RommConnectInput {
    pub server_url: String,
    pub api_token: String,
    pub pinned_cert_sha256: Option<String>,
    pub allow_insecure_remote: bool,
}

impl fmt::Debug for RommConnectInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RommConnectInput")
            .field("server_url", &self.server_url)
            .field("api_token", &"<redacted>")
            .field("pinned_cert_sha256", &self.pinned_cert_sha256)
            .field("allow_insecure_remote", &self.allow_insecure_remote)
            .finish()
    }
}

/// Per-platform RomM sync and system mapping configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RommPlatformConfig {
    pub platform_id: u64,
    pub slug: String,
    pub name: String,
    pub rom_count: u64,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_folder: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_extract: bool,
}

/// Snapshot of RomM connection and sync state shown in Stores Hub.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RommStatusSnapshot {
    pub connected: bool,
    pub server_url: String,
    pub username: String,
    pub pinned_cert_sha256: Option<String>,
    pub allow_insecure_remote: bool,
    pub platforms: Vec<RommPlatformConfig>,
    pub synced_games: usize,
    pub installed_games: usize,
    pub excluded_count: usize,
    pub last_synced_at: Option<String>,
    pub last_error: Option<String>,
    pub syncing: bool,
    pub device_id: Option<String>,
    pub device_name: String,
    pub pending_save_uploads: usize,
    pub save_sync_scope_error: bool,
}

/// Summary returned by flushing pending offline RomM save uploads.
pub use irori_service_types::ports::RommPendingSyncReport;

/// One RomM game removed from the library, as listed in the removed-games
/// dialog. `title` is `None` when only its RomM ID is known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RommExcludedGame {
    pub rom_id: u64,
    pub title: Option<String>,
    pub platform_name: Option<String>,
}

/// Summary returned by a RomM sync pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RommSyncReport {
    pub platforms: usize,
    pub games: usize,
    pub added: usize,
    pub removed: usize,
}

/// Typed RomM connection errors surfaced to the RomM detail dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RommError {
    UntrustedCertificate { sha256: String },
    CertificateChanged { expected: String, actual: String },
    InsecureRemoteUrl,
    Unauthorized,
    Forbidden,
}

impl fmt::Display for RommError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UntrustedCertificate { sha256 } => {
                write!(
                    f,
                    "RomM server certificate is not trusted (SHA-256: {sha256})"
                )
            }
            Self::CertificateChanged { expected, actual } => write!(
                f,
                "RomM server certificate changed (expected {expected}, got {actual})"
            ),
            Self::InsecureRemoteUrl => f.write_str(
                "plain HTTP is only allowed for localhost or private LAN servers unless insecure remote connections are explicitly enabled",
            ),
            Self::Unauthorized => {
                f.write_str("RomM rejected the API token (HTTP 401 Unauthorized)")
            }
            Self::Forbidden => {
                f.write_str("RomM denied access for this API token (HTTP 403 Forbidden)")
            }
        }
    }
}

impl std::error::Error for RommError {}

/// Outcome of signing one installed emulator into RetroAchievements.
#[derive(Debug, Clone)]
pub struct EmulatorSignIn {
    pub engine: String,
    pub name: String,
    pub result: std::result::Result<cheevos::Outcome, String>,
}

/// Capability trait exposing ROM scanning, LaunchBox, RomM, ScummVM, and
/// RetroAchievements operations without depending on `irori-emulation`.
#[irori_core::async_trait]
pub trait EmulationPort: Send + Sync {
    fn has_games(&self) -> bool;
    fn scan_report(&self) -> Vec<FolderScanSummary>;
    fn scan_folder_preview(&self, folder: &Path) -> Vec<RomEntry>;
    fn scan_folder_preview_report(
        &self,
        folder: &Path,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        self.scan_folder_preview_report_for_system(folder, None)
    }
    fn preview_for_system(
        &self,
        folder: &Path,
        _system: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize) {
        self.scan_folder_preview_report(folder)
    }
    fn scan_folder_preview_report_for_system(
        &self,
        folder: &Path,
        system_override: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize);
    fn scan_files_preview_report_for_system(
        &self,
        files: &[PathBuf],
        system_override: Option<&str>,
    ) -> (Vec<(RomEntry, Option<String>)>, usize);
    fn parse_rom_title(&self, raw: &str) -> String;
    fn has_dos_program(&self, folder: &Path) -> bool;

    async fn add_game(
        &self,
        path: &Path,
        system: Option<&str>,
        title: Option<String>,
    ) -> Result<GameId>;
    async fn add_games_batch(&self, entries: Vec<RomEntry>) -> Result<Vec<GameId>>;

    fn scummvm_targets(&self) -> HashMap<String, PathBuf>;
    async fn upsert_scummvm_entries(
        &self,
        items: Vec<ScummvmUpsertItem>,
    ) -> Result<ScummvmUpsertReport>;

    fn launchbox_status(&self) -> LaunchBoxStatus;
    async fn download_launchbox(&self) -> Result<()>;
    fn launchbox_game(&self, app_name: &str) -> Option<LaunchBoxGame>;
    async fn search_launchbox(&self, app_name: &str, query: &str) -> Result<Vec<LaunchBoxGame>>;
    async fn search_launchbox_system(
        &self,
        system: &str,
        query: &str,
    ) -> Result<Vec<LaunchBoxGame>>;

    fn romm_status(&self) -> RommStatusSnapshot;
    fn romm_excluded_games(&self) -> Vec<RommExcludedGame>;
    fn reload_romm_visibility(&self);
    async fn connect_romm(&self, input: RommConnectInput) -> Result<RommStatusSnapshot>;
    async fn disconnect_romm(&self) -> Result<()>;
    async fn sync_romm(&self) -> Result<RommSyncReport>;
    async fn restore_romm_excluded(&self) -> Result<usize>;
    /// Restore one removed game; `true` when it is back in the library now.
    async fn restore_romm_excluded_game(&self, rom_id: u64) -> Result<bool>;
    async fn update_romm_platforms(&self, platforms: Vec<RommPlatformConfig>) -> Result<()>;
    async fn sync_pending_romm_saves(&self) -> Result<RommPendingSyncReport>;

    fn retro_login_input(&self, username: &str, api_key: &str) -> String;
    async fn retro_sign_in_emulators(
        &self,
        username: &str,
        password: &str,
        hardcore: bool,
        options: cheevos::SignInOptions,
    ) -> Result<Vec<EmulatorSignIn>>;
}
