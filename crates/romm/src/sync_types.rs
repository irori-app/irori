//! Serde models and deterministic MD5 helpers for RomM's Device Sync Protocol.

use std::io::{Cursor, Read as _};
use std::path::Path;

use md5::{Digest as _, Md5};
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::error::RommError;
use crate::types::null_as_default;

/// Maximum save or save-state download size accepted by the protocol client
/// (256 MiB).
pub const MAX_SAVE_BYTES: usize = 256 * 1024 * 1024;

/// Maximum decompressed bytes hashed when computing a zip archive's content MD5
/// (256 MiB).
pub const MAX_ZIP_HASH_BYTES: usize = 256 * 1024 * 1024;

/// Maximum entry count allowed when computing a zip archive's content MD5.
pub const MAX_ZIP_HASH_ENTRIES: usize = 1024;

/// Payload for `POST /api/devices`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DeviceCreateRequest {
    pub name: String,
    pub platform: String,
    pub client: String,
    pub client_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mac_address: Option<String>,
    pub sync_mode: String,
    pub allow_existing: bool,
    pub allow_duplicate: bool,
    pub reset_syncs: bool,
}

impl DeviceCreateRequest {
    /// Build an idempotent API-mode registration request for Irori.
    pub fn for_irori(
        name: impl Into<String>,
        platform: impl Into<String>,
        client_version: impl Into<String>,
        hostname: Option<String>,
    ) -> Self {
        Self {
            name: name.into(),
            platform: platform.into(),
            client: "irori".to_string(),
            client_version: client_version.into(),
            hostname,
            mac_address: None,
            sync_mode: "api".to_string(),
            allow_existing: true,
            allow_duplicate: false,
            reset_syncs: false,
        }
    }
}

/// Response from `POST /api/devices`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceResponse {
    #[serde(deserialize_with = "null_as_default")]
    pub device_id: String,
    #[serde(deserialize_with = "null_as_default")]
    pub name: String,
    pub created_at: Option<String>,
    pub sync_enabled: Option<bool>,
}

/// Local save metadata sent to `POST /api/sync/negotiate`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientSaveState {
    pub rom_id: u64,
    pub file_name: String,
    pub slot: Option<String>,
    pub emulator: Option<String>,
    pub content_hash: Option<String>,
    /// RFC 3339 UTC timestamp.
    pub updated_at: String,
    pub file_size_bytes: u64,
}

/// Request payload for `POST /api/sync/negotiate`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SyncNegotiateRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    pub saves: Vec<ClientSaveState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rom_ids: Option<Vec<u64>>,
    pub restore_unlisted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emulators: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cores: Option<Vec<String>>,
}

/// Action returned by RomM for one save entry during sync negotiation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncAction {
    Upload,
    Download,
    Conflict,
    Delete,
    #[default]
    NoOp,
    #[serde(other)]
    Unknown,
}

/// One operation inside [`SyncNegotiateResponse`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncOperation {
    pub action: SyncAction,
    #[serde(deserialize_with = "null_as_default")]
    pub rom_id: u64,
    pub save_id: Option<u64>,
    #[serde(deserialize_with = "null_as_default")]
    pub file_name: String,
    pub slot: Option<String>,
    pub emulator: Option<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub reason: String,
    pub server_updated_at: Option<String>,
    pub server_content_hash: Option<String>,
}

/// Response from `POST /api/sync/negotiate`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncNegotiateResponse {
    #[serde(deserialize_with = "null_as_default")]
    pub session_id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub operations: Vec<SyncOperation>,
    #[serde(deserialize_with = "null_as_default")]
    pub total_upload: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub total_download: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub total_conflict: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub total_no_op: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub total_delete: u64,
}

/// Parameters for `POST /api/saves`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveUploadParams {
    pub rom_id: u64,
    pub file_name: String,
    pub slot: Option<String>,
    pub emulator: Option<String>,
    pub emulator_version: Option<String>,
    pub core: Option<String>,
    pub core_version: Option<String>,
    pub device_id: Option<String>,
    pub content_hash: Option<String>,
    pub session_id: Option<u64>,
    pub overwrite: bool,
    pub autocleanup: bool,
    pub autocleanup_limit: u32,
}

/// Stored save record returned by `POST /api/saves`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveRecord {
    #[serde(deserialize_with = "null_as_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub rom_id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub file_name: String,
    #[serde(deserialize_with = "null_as_default")]
    pub file_size_bytes: u64,
    pub slot: Option<String>,
    pub emulator: Option<String>,
    pub content_hash: Option<String>,
    pub channel_id: Option<String>,
    pub origin_device_id: Option<String>,
    pub updated_at: Option<String>,
}

/// Parameters for `GET /api/saves/{save_id}/content`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveDownloadParams {
    pub save_id: u64,
    pub device_id: Option<String>,
    pub session_id: Option<u64>,
    pub optimistic: bool,
}

/// Downloaded save or save-state bytes and response metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedAsset {
    pub bytes: Vec<u8>,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub save_path_header: Option<String>,
}

/// Payload for `POST /api/saves/{save_id}/downloaded`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SaveDownloadedRequest {
    pub device_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}

/// Payload for `POST /api/sync/sessions/{session_id}/complete`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SyncCompleteRequest {
    pub operations_completed: u64,
    pub operations_failed: u64,
}

/// Summary of a completed sync session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncSessionSummary {
    #[serde(deserialize_with = "null_as_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub device_id: String,
    #[serde(deserialize_with = "null_as_default")]
    pub status: String,
    #[serde(deserialize_with = "null_as_default")]
    pub operations_planned: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub operations_completed: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub operations_failed: u64,
}

/// Response from `POST /api/sync/sessions/{session_id}/complete`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncCompleteResponse {
    pub session: SyncSessionSummary,
}

/// Stored save state returned by `GET /api/states` and `POST /api/states`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StateRecord {
    #[serde(deserialize_with = "null_as_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub rom_id: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub file_name: String,
    #[serde(deserialize_with = "null_as_default")]
    pub file_size_bytes: u64,
    pub emulator: Option<String>,
    pub core: Option<String>,
    pub content_hash: Option<String>,
    pub origin_device_id: Option<String>,
    pub updated_at: Option<String>,
}

/// Parameters for `POST /api/states`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateUploadParams {
    pub rom_id: u64,
    pub file_name: String,
    pub emulator: Option<String>,
    pub emulator_version: Option<String>,
    pub core: Option<String>,
    pub core_version: Option<String>,
    pub device_id: Option<String>,
}

/// Compute lowercase 32-character hex MD5 digest of `bytes`.
pub fn md5_hex(bytes: &[u8]) -> String {
    let mut hasher = Md5::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Stream a file from disk and compute its lowercase hex MD5 digest.
pub fn md5_file(path: &Path) -> Result<String, RommError> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Md5::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            hasher.update(chunk);
        }
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Compute RomM's canonical zip content MD5: for each non-directory member in
/// lexicographical order of entry name, compute `"{name}:{entry_md5}"`, join
/// with `"\n"` (no trailing newline), and hash that UTF-8 string with MD5.
///
/// Enforces entry-count and decompressed-byte limits to guard against zip bombs.
pub fn zip_content_md5_hex(zip_bytes: &[u8]) -> Result<String, RommError> {
    let mut archive = ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|err| RommError::Decode(format!("invalid zip archive: {err}")))?;
    if archive.len() > MAX_ZIP_HASH_ENTRIES {
        return Err(RommError::SaveTooLarge {
            limit: MAX_ZIP_HASH_BYTES,
        });
    }

    let mut names: Vec<String> = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|err| RommError::Decode(format!("reading zip entry {i}: {err}")))?;
        let name = entry
            .name()
            .map_err(|err| RommError::Decode(format!("invalid zip entry name at {i}: {err}")))?
            .into_owned();
        if !name.ends_with('/') {
            names.push(name);
        }
    }
    names.sort();

    let mut lines: Vec<String> = Vec::with_capacity(names.len());
    let mut budget = MAX_ZIP_HASH_BYTES;
    let mut buf = [0u8; 64 * 1024];
    for name in &names {
        let mut entry = archive
            .by_name(name)
            .map_err(|err| RommError::Decode(format!("reading zip entry {name}: {err}")))?;
        let mut entry_hasher = Md5::new();
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if n > budget {
                return Err(RommError::SaveTooLarge {
                    limit: MAX_ZIP_HASH_BYTES,
                });
            }
            budget -= n;
            if let Some(chunk) = buf.get(..n) {
                entry_hasher.update(chunk);
            }
        }
        let digest = hex::encode(entry_hasher.finalize());
        lines.push(format!("{name}:{digest}"));
    }

    let combined = lines.join("\n");
    Ok(md5_hex(combined.as_bytes()))
}
