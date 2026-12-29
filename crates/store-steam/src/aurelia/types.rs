//! Deserialized JSON types returned by `aurelia --json ...` commands.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

/// Output of `aurelia --json login --health`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AureliaLoginHealth {
    pub logged_in: bool,
    pub account: Option<String>,
    pub steam_id: Option<u64>,
    pub web_token: bool,
    pub daemon: bool,
}

/// Intermediate event emitted on stderr by `aurelia --json login --qr`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AureliaQrEvent {
    Challenge(String),
    Scanned,
}

/// Final approved login result returned by `aurelia --json login --qr`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AureliaQrLoginResult {
    pub account: Option<String>,
    pub steam_id: Option<u64>,
}

/// Output of `aurelia --json capabilities`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaCapabilities {
    pub version: String,
    pub schema: u32,
    pub features: Vec<String>,
    pub events: Vec<String>,
    pub commands: Value,
}

/// Entry returned by `aurelia --json list`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaGame {
    pub app_id: u32,
    pub name: String,
    pub playtime_forever_minutes: Option<u32>,
    pub is_installed: bool,
    pub install_path: Option<String>,
    pub update_available: bool,
    pub active_branch: String,
    pub is_owned: bool,
    pub is_family_shared: bool,
    pub platform: Option<String>,
}

/// Output of `aurelia --json info <app_id> [--extended]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaGameInfo {
    pub app_id: u32,
    pub name: String,
    pub categories: Vec<String>,
    pub genres: Vec<String>,
    pub drm_notice: Option<String>,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

/// Output of `aurelia --json install --dry-run <app_id>`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaInstallEstimate {
    pub app_id: u32,
    pub platform: String,
    pub download_size: u64,
    pub disk_size: u64,
    pub depot_count: usize,
    pub languages: Vec<String>,
    pub default_language: Option<String>,
    pub installed_language: Option<String>,
}

/// One launch target returned by `aurelia --json launch-targets <app_id>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AureliaLaunchTarget {
    pub id: String,
    pub platform: String,
    pub steam_mode: Option<String>,
    pub flags: Vec<String>,
    pub available: bool,
    pub missing: Option<String>,
    pub default: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct AureliaLaunchTargetsResponse {
    pub app_id: u32,
    pub targets: Vec<AureliaLaunchTarget>,
}

/// Entry inside `aurelia --json update` response.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaUpdateEntry {
    pub app_id: u32,
    pub name: String,
    pub active_branch: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct AureliaUpdateCheckResponse {
    pub updates: Vec<AureliaUpdateEntry>,
}

/// One conflict entry reported by `aurelia --json cloud sync`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaCloudConflict {
    pub filename: String,
    pub local_path: String,
    pub local_size: u64,
    pub local_timestamp: u64,
    pub cloud_size: u64,
    pub cloud_timestamp: u64,
}

/// Output of `aurelia --json cloud sync <app_id>`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaCloudSyncResult {
    pub app_id: u32,
    pub direction: String,
    pub remote_root: String,
    pub status: String,
    pub downloaded: Vec<String>,
    pub uploaded: Vec<String>,
    pub conflicts: Vec<AureliaCloudConflict>,
    pub skipped: Vec<String>,
    pub failed: Vec<String>,
}

/// One Steam Workshop item returned by `aurelia --json workshop {browse,info,list}`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct AureliaWorkshopItem {
    pub id: u64,
    pub app_id: u32,
    pub creator: u64,
    pub title: String,
    pub hcontent_file: u64,
    pub file_url: String,
    pub file_size: u64,
    pub time_created: i64,
    pub time_updated: i64,
    pub children: Vec<u64>,
    pub preview_url: String,
    pub previews: Vec<String>,
    pub short_description: String,
    pub tags: Vec<String>,
    pub creator_id: String,
    pub creator_name: String,
    pub subscriptions: u32,
    pub lifetime_subscriptions: u32,
    pub favorited: u32,
    pub views: u32,
    pub votes_up: u32,
    pub votes_down: u32,
    pub vote_score: f32,
}

/// Output of `aurelia --json workshop browse <app_id>`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AureliaWorkshopBrowsePage {
    pub app_id: u32,
    pub total: u32,
    pub next_cursor: String,
    pub items: Vec<AureliaWorkshopItem>,
}

/// Entry inside `aurelia --json workshop status <app_id>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct AureliaWorkshopStatusItem {
    pub id: u64,
    pub title: String,
    pub installed: bool,
    pub subscribed: bool,
    pub update_available: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct WorkshopStatusResponse {
    pub items: Vec<AureliaWorkshopStatusItem>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct WorkshopSubscribedResponse {
    pub subscribed: Vec<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct WorkshopUnsubscribedResponse {
    pub unsubscribed: Vec<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct WorkshopUninstalledResponse {
    pub uninstalled: Vec<u64>,
}
