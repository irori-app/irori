//! Persistent local sync state for RomM save synchronization.
//!
//! Stored atomically in `<config_dir>/romm-save-sync.json` (non-secret;
//! credentials remain exclusively in `<config_dir>/romm-auth.json` via
//! `irori-secrets`). Tracks the registered RomM `device_id` bound to a
//! specific `server_url`, per-`rom_id` save sync baselines, synced save-state
//! hashes, and `pending_upload` flags for offline gameplay reconciliation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Default RomM save slot used for bidirectional save sync.
pub(crate) const DEFAULT_SAVE_SLOT: &str = "autosave";

/// Current schema version for `romm-save-sync.json`.
pub(crate) const SAVE_SYNC_SCHEMA_VERSION: u32 = 1;

/// One synced save-state entry tracked per game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct SyncedStateRecord {
    pub state_id: u64,
    pub content_hash: String,
    pub emulator: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// Per-ROM local sync baseline and offline upload state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct RommGameSyncRecord {
    pub slot: String,
    pub emulator: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_save_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_synced_md5: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_local_mtime: Option<u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub synced_states: BTreeMap<String, SyncedStateRecord>,
    /// True when the game exited while offline or after a transient upload
    /// failure, so the next online launch or manual sync reconciles local
    /// progress before any download can overwrite it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pending_upload: bool,
}

impl RommGameSyncRecord {
    pub(crate) fn effective_slot(&self) -> &str {
        let trimmed = self.slot.trim();
        if trimmed.is_empty() {
            DEFAULT_SAVE_SLOT
        } else {
            trimmed
        }
    }
}

/// Non-secret RomM save sync state persisted in
/// `<config_dir>/romm-save-sync.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct RommSaveSyncFile {
    pub schema_version: u32,
    pub server_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    pub device_name: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub scope_error: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub games: BTreeMap<u64, RommGameSyncRecord>,
}

impl Default for RommSaveSyncFile {
    fn default() -> Self {
        Self {
            schema_version: SAVE_SYNC_SCHEMA_VERSION,
            server_url: String::new(),
            device_id: None,
            device_name: String::new(),
            scope_error: false,
            games: BTreeMap::new(),
        }
    }
}

impl RommSaveSyncFile {
    /// Count how many games have local offline changes waiting to upload.
    pub(crate) fn pending_upload_count(&self) -> usize {
        self.games.values().filter(|g| g.pending_upload).count()
    }

    /// Reset server-bound device ID and baselines when connecting to a
    /// different RomM server URL.
    pub(crate) fn reset_for_server(&mut self, server_url: &str) {
        if self.server_url != server_url {
            self.server_url = server_url.to_string();
            self.device_id = None;
            self.scope_error = false;
            self.games.clear();
        }
    }
}
