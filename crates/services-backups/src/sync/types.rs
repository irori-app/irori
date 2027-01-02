//! Public sync status, report, device, conflict, and rclone summary types.

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};

use irori_core::{GameId, Runner};
use irori_services::Backend;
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

/// A computer seen during sync, with recovery available if it has cloud copies.
pub struct SyncedDevice<'a> {
    pub device: &'a SyncDevice,
    pub has_cloud_copies: bool,
}

impl SyncStatus {
    /// Prefer explicitly listed copies and indexed saves over library-only entries.
    pub fn merged_devices<'a>(&'a self, copies: &'a [SyncDevice]) -> Vec<SyncedDevice<'a>> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (devices, has_cloud_copies) in [
            (copies, true),
            (self.cloud_save_devices.as_slice(), true),
            (
                self.last
                    .as_ref()
                    .map_or(&[][..], |last| last.devices.as_slice()),
                false,
            ),
        ] {
            for device in devices {
                if seen.insert(device.id.as_str()) {
                    out.push(SyncedDevice {
                        device,
                        has_cloud_copies,
                    });
                }
            }
        }
        out
    }

    /// Resolve conflict subjects from the local library or a remote sideload.
    pub fn conflict_titles(&self, b: &Backend) -> HashMap<String, String> {
        self.conflicts
            .iter()
            .filter_map(|c| {
                let (runner, app) = c.subject.split_once(':')?;
                let runner = Runner::from_id(runner)?;
                let id = GameId::new(runner.clone(), app);
                let title = b.game(&id).map(|g| g.title.clone()).or_else(|| {
                    (runner == Runner::Sideload).then(|| {
                        self.remote_sideloads
                            .iter()
                            .find(|r| r.app_name == app)
                            .map(|r| r.title.clone())
                    })?
                })?;
                Some((c.subject.clone(), title))
            })
            .collect()
    }
}
