//! Public sync status, report, device, conflict, and rclone summary types.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

use super::merge::ConflictField;
use super::sideload::RemoteSideload;

/// Another device that syncs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncDevice {
    pub id: String,
    pub name: String,
    /// `linux`, `windows`, `macos`.
    pub os: String,
    pub irori_version: String,
    /// RFC 3339 time it last wrote its file.
    pub updated: String,
}

/// A change made here that lost to one made at about the same time on
/// another device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncConflict {
    pub field: ConflictField,
    /// The game key, category name or year.
    pub subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// The device whose change was kept, by name.
    pub device: String,
    /// RFC 3339 time of the change that was kept.
    pub at: String,
}

/// How the last sync went.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncReport {
    /// RFC 3339 time it ran.
    pub at: String,
    /// Why it failed.
    pub error: Option<String>,
    pub devices: Vec<SyncDevice>,
    /// Values other devices changed here.
    pub changed: usize,
    pub sessions_added: usize,
    /// Files that could not be used: unreadable, or from a newer Irori.
    pub skipped: Vec<String>,
    /// Some files came from a newer Irori.
    pub newer_version: bool,
    /// True when the last sync failed because Google Drive OAuth credentials expired.
    #[serde(default)]
    pub session_expired: bool,
}

/// rclone as the settings page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RcloneInfo {
    pub program: String,
    pub version: Option<String>,
    /// The remotes set up in rclone, or why they couldn't be listed.
    pub remotes: Result<Vec<String>, String>,
}

/// What the settings page shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SyncStatus {
    pub device_id: String,
    pub device_name: String,
    pub last: Option<SyncReport>,
    /// RFC 3339 time of the last sync that worked.
    pub last_success: Option<String>,
    /// Newest first.
    pub conflicts: Vec<SyncConflict>,
    /// Sideloaded games seen on other computers that are not here (excluding
    /// ones the user dismissed on this computer).
    pub remote_sideloads: Vec<RemoteSideload>,
    /// How many remote sideloaded games are currently dismissed on this computer.
    pub dismissed_sideload_count: usize,
    /// Other devices discovered with indexed Ludusavi saves on the current target.
    pub cloud_save_devices: Vec<SyncDevice>,
    pub running: bool,
}
